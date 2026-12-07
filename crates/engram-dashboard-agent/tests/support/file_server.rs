//! Local servers for the runtime store's tests (`tests/runtime_fetch.rs`, `tests/runtime_npm.rs`): a file server whose
//! reply a test picks per request path, over plain HTTP or TLS with the committed test certificate (`tests/fixtures/tls/`),
//! and a CONNECT proxy.
//! Each counts the connections it accepts and runs on std threads; dropping it stops it and wakes the replies that wait.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};

/// The test CA's certificate (DER) — the trust anchor a TLS test hands the client.
pub const TEST_CA_DER: &[u8] = include_bytes!("../fixtures/tls/test-ca.der");
const TEST_SERVER_DER: &[u8] = include_bytes!("../fixtures/tls/test-server.der");
const TEST_ONLY_SERVER_KEY_DER: &[u8] =
    include_bytes!("../fixtures/tls/test-only-server-key.pk8.der");

/// What the file server answers one request with. Every reply closes the connection afterwards.
#[derive(Debug, Clone)]
pub enum Reply {
    Ok(Vec<u8>),
    Status(u16),
    /// A 302 with this `Location`.
    Redirect(String),
    /// Sends `body` with no length, then closes.
    Unsized(Vec<u8>),
    /// Announces `declared` bytes, sends `body`, then closes.
    Short {
        declared: u64,
        body: Vec<u8>,
    },
    /// Announces `declared` bytes, sends `head`, then sends nothing more until the server is dropped.
    Stall {
        declared: u64,
        head: Vec<u8>,
    },
    /// Sends `body` with no length, then keeps the connection open until `gate` opens (or the server is dropped).
    Hold {
        body: Vec<u8>,
        gate: Gate,
    },
    /// Sends `chunk` every `every` with no length, until the server is dropped.
    Trickle {
        chunk: Vec<u8>,
        every: Duration,
    },
}

type Route = dyn Fn(&str) -> Reply + Send + Sync;

/// A one-way switch a test opens to let a held reply finish.
#[derive(Debug, Clone, Default)]
pub struct Gate(Arc<(Mutex<bool>, Condvar)>);

impl Gate {
    pub fn open(&self) {
        *self.0 .0.lock().unwrap() = true;
        self.0 .1.notify_all();
    }

    /// True once open; false after `timeout` otherwise.
    fn wait(&self, timeout: Duration) -> bool {
        let guard = self.0 .0.lock().unwrap();
        let (guard, _) = self
            .0
             .1
            .wait_timeout_while(guard, timeout, |open| !*open)
            .unwrap();
        *guard
    }
}

/// Set once by `Drop`; waiting replies wake on it.
#[derive(Default)]
struct Stop {
    stopped: Mutex<bool>,
    wake: Condvar,
}

impl Stop {
    fn stop(&self) {
        *self.stopped.lock().unwrap() = true;
        self.wake.notify_all();
    }

    fn is_stopped(&self) -> bool {
        *self.stopped.lock().unwrap()
    }

    /// True once stopped; false after `timeout` otherwise.
    fn wait(&self, timeout: Duration) -> bool {
        let guard = self.stopped.lock().unwrap();
        let (guard, _) = self
            .wake
            .wait_timeout_while(guard, timeout, |stopped| !*stopped)
            .unwrap();
        *guard
    }
}

/// A listener on 127.0.0.1 that runs `serve` for each connection on its own thread.
struct Listener {
    addr: SocketAddr,
    accepted: Arc<AtomicUsize>,
    stop: Arc<Stop>,
}

impl Listener {
    fn start(serve: impl Fn(TcpStream, &Stop) + Send + Sync + 'static) -> Listener {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind 127.0.0.1");
        let addr = listener.local_addr().expect("local addr");
        let accepted = Arc::new(AtomicUsize::new(0));
        let stop = Arc::new(Stop::default());
        let serve = Arc::new(serve);
        {
            let (accepted, stop) = (accepted.clone(), stop.clone());
            std::thread::spawn(move || {
                for stream in listener.incoming() {
                    if stop.is_stopped() {
                        break;
                    }
                    let Ok(stream) = stream else { continue };
                    accepted.fetch_add(1, Ordering::SeqCst);
                    let (serve, stop) = (serve.clone(), stop.clone());
                    std::thread::spawn(move || serve(stream, &stop));
                }
            });
        }
        Listener {
            addr,
            accepted,
            stop,
        }
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.stop.stop();
        // Wakes the blocked `accept`; the loop sees the stop and ends without counting it.
        let _ = TcpStream::connect(self.addr);
    }
}

pub struct FileServer {
    listener: Listener,
    tls: bool,
    paths: Arc<Mutex<Vec<String>>>,
}

impl FileServer {
    pub fn http(route: impl Fn(&str) -> Reply + Send + Sync + 'static) -> FileServer {
        FileServer::start(Arc::new(route), None)
    }

    pub fn https(route: impl Fn(&str) -> Reply + Send + Sync + 'static) -> FileServer {
        FileServer::start(Arc::new(route), Some(server_tls()))
    }

    fn start(route: Arc<Route>, tls: Option<Arc<rustls::ServerConfig>>) -> FileServer {
        let paths = Arc::new(Mutex::new(Vec::new()));
        let is_tls = tls.is_some();
        let listener = {
            let paths = paths.clone();
            Listener::start(move |tcp, stop| {
                let result = match &tls {
                    Some(config) => {
                        let connection =
                            rustls::ServerConnection::new(config.clone()).expect("tls session");
                        let mut stream = rustls::StreamOwned::new(connection, tcp);
                        serve_file(&mut stream, &*route, &paths, stop).and_then(|()| {
                            stream.conn.send_close_notify();
                            stream.flush()
                        })
                    }
                    None => {
                        let mut stream = tcp;
                        let result = serve_file(&mut stream, &*route, &paths, stop);
                        let _ = stream.shutdown(Shutdown::Write);
                        result
                    }
                };
                // A client that gave up mid-reply is part of several tests.
                let _ = result;
            })
        };
        FileServer {
            listener,
            tls: is_tls,
            paths,
        }
    }

    /// `http://127.0.0.1:<port>/` (or `https://`).
    pub fn base(&self) -> String {
        let scheme = if self.tls { "https" } else { "http" };
        format!("{scheme}://127.0.0.1:{}/", self.port())
    }

    pub fn port(&self) -> u16 {
        self.listener.addr.port()
    }

    /// Connections accepted so far (each reply closes its connection, so one per request).
    pub fn connections(&self) -> usize {
        self.listener.accepted.load(Ordering::SeqCst)
    }

    /// The request paths served so far, in order.
    pub fn paths(&self) -> Vec<String> {
        self.paths.lock().unwrap().clone()
    }
}

fn serve_file(
    stream: &mut (impl Read + Write),
    route: &Route,
    paths: &Mutex<Vec<String>>,
    stop: &Stop,
) -> io::Result<()> {
    let head = read_head(stream)?;
    let path = head
        .split_whitespace()
        .nth(1)
        .ok_or_else(|| io::Error::other("no request path"))?
        .to_owned();
    paths.lock().unwrap().push(path.clone());
    match route(&path) {
        Reply::Ok(body) => {
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            )?;
            stream.write_all(&body)?;
        }
        Reply::Status(code) => {
            write!(
                stream,
                "HTTP/1.1 {code} Status\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            )?;
        }
        Reply::Redirect(location) => {
            write!(
                stream,
                "HTTP/1.1 302 Found\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            )?;
        }
        Reply::Unsized(body) => {
            write!(stream, "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n")?;
            stream.write_all(&body)?;
        }
        Reply::Short { declared, body } => {
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {declared}\r\nConnection: close\r\n\r\n"
            )?;
            stream.write_all(&body)?;
        }
        Reply::Stall { declared, head } => {
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {declared}\r\nConnection: close\r\n\r\n"
            )?;
            stream.write_all(&head)?;
            stream.flush()?;
            while !stop.wait(Duration::from_secs(3600)) {}
        }
        Reply::Hold { body, gate } => {
            write!(stream, "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n")?;
            stream.write_all(&body)?;
            stream.flush()?;
            while !gate.wait(Duration::from_millis(50)) && !stop.is_stopped() {}
        }
        Reply::Trickle { chunk, every } => {
            write!(stream, "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n")?;
            while !stop.is_stopped() {
                stream.write_all(&chunk)?;
                stream.flush()?;
                if stop.wait(every) {
                    break;
                }
            }
        }
    }
    stream.flush()
}

/// The request line and headers, up to the blank line.
fn read_head(stream: &mut impl Read) -> io::Result<String> {
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        if stream.read(&mut byte)? == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        head.push(byte[0]);
    }
    String::from_utf8(head).map_err(io::Error::other)
}

fn server_tls() -> Arc<rustls::ServerConfig> {
    #[allow(deprecated)]
    let provider = rustls::crypto::ring::default_provider();
    let config = rustls::ServerConfig::builder_with_provider(Arc::new(provider))
        .with_safe_default_protocol_versions()
        .expect("protocol versions")
        .with_no_client_auth()
        .with_single_cert(
            vec![CertificateDer::from(TEST_SERVER_DER.to_vec())],
            PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(TEST_ONLY_SERVER_KEY_DER.to_vec())),
        )
        .expect("test certificate and key");
    Arc::new(config)
}

/// An HTTP CONNECT proxy that tunnels to whatever host and port the client names.
pub struct ConnectProxy {
    listener: Listener,
}

impl ConnectProxy {
    pub fn start() -> ConnectProxy {
        ConnectProxy {
            listener: Listener::start(|mut client, _| {
                let _ = tunnel(&mut client);
            }),
        }
    }

    /// A proxy that reads each CONNECT and closes without a reply.
    pub fn silent() -> ConnectProxy {
        ConnectProxy {
            listener: Listener::start(|mut client, _| {
                let _ = read_head(&mut client);
            }),
        }
    }

    /// A proxy that answers every CONNECT with `status` (407 = wrong credentials) and tunnels nothing.
    pub fn refusing(status: u16) -> ConnectProxy {
        ConnectProxy {
            listener: Listener::start(move |mut client, _| {
                let _ = read_head(&mut client).and_then(|_| {
                    write!(
                        client,
                        "HTTP/1.1 {status} Refused\r\nContent-Length: 0\r\n\r\n"
                    )
                });
            }),
        }
    }

    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}", self.listener.addr.port())
    }

    /// Connections accepted so far — each is one CONNECT.
    pub fn connections(&self) -> usize {
        self.listener.accepted.load(Ordering::SeqCst)
    }
}

fn tunnel(client: &mut TcpStream) -> io::Result<()> {
    let mut reader = BufReader::new(client.try_clone()?);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let target = match line.split_whitespace().collect::<Vec<_>>()[..] {
        ["CONNECT", target, _] => target.to_owned(),
        _ => return Err(io::Error::other("not a CONNECT request")),
    };
    loop {
        line.clear();
        if reader.read_line(&mut line)? == 0 || line == "\r\n" {
            break;
        }
    }
    let upstream = TcpStream::connect(target)?;
    client.write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")?;
    let mut to_upstream = upstream.try_clone()?;
    let mut from_client = reader;
    let forward = std::thread::spawn(move || {
        let _ = io::copy(&mut from_client, &mut to_upstream);
        let _ = to_upstream.shutdown(Shutdown::Write);
    });
    let mut from_upstream = upstream;
    let _ = io::copy(&mut from_upstream, client);
    let _ = client.shutdown(Shutdown::Write);
    let _ = forward.join();
    Ok(())
}
