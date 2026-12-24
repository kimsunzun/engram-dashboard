//! The runtime downloader over local servers (ADR-0469): replies, failures, bounds, cancel, redirects, TLS and proxies.
//! Timeouts are shortened through `HttpFetcher::for_tests`; the socket timeouts are ureq's, so those tests wait real time
//! (milliseconds), and every other real-time limit here is a hang guard.

mod support {
    pub mod file_server;
}

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use engram_dashboard_agent::runtime::cancel::Cancel;
use engram_dashboard_agent::runtime::fetch::{
    FetchError, FetchFailure, FetchLimits, FetchTarget, HttpFetcher, ProxySettings, MAX_REDIRECTS,
};
use engram_dashboard_agent::runtime::lock::{HostLock, PluginLock, Registry, Tarball};
use sha2::{Digest, Sha256, Sha512};
use support::file_server::{ConnectProxy, FileServer, Gate, Reply, TEST_CA_DER};
use url::Url;

/// Short waits so a failing case ends in milliseconds; no retries unless a test asks.
fn limits() -> FetchLimits {
    FetchLimits {
        resolve: Duration::from_secs(5),
        connect: Duration::from_secs(5),
        per_read: Duration::from_secs(5),
        total: Duration::from_secs(60),
        retries: 0,
        backoff: Duration::from_millis(1),
        ..FetchLimits::default()
    }
}

fn fetcher(limits: FetchLimits) -> HttpFetcher {
    HttpFetcher::for_tests(&ProxySettings::default(), limits, Some(TEST_CA_DER)).expect("fetcher")
}

fn sha512(bytes: &[u8]) -> [u8; 64] {
    Sha512::digest(bytes).into()
}

fn registry(base: &str) -> Registry {
    PluginLock::parse(&format!("registry = \"{base}\"\n[adapters]\n"))
        .expect("plugin lock")
        .registry
}

fn tarball(base: &str, path: &str, bytes: &[u8]) -> Tarball {
    Tarball {
        entry: "node_modules/pkg".into(),
        version: "1.0.0".into(),
        url: Url::parse(&format!("{base}{path}")).expect("tarball url"),
        sha512: sha512(bytes),
    }
}

/// A tarball target on `server`'s origin whose bytes must be `bytes`.
fn target(server: &FileServer, path: &str, bytes: &[u8]) -> FetchTarget {
    let base = server.base();
    FetchTarget::npm_tarball(&registry(&base), &tarball(&base, path, bytes))
}

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Scratch {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "engram-fetch-{tag}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).expect("scratch folder");
        Scratch(dir)
    }

    fn dest(&self) -> PathBuf {
        self.0.join("file.tgz")
    }

    /// The names in the folder — a failed download must leave none.
    fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(&self.0)
            .expect("read scratch")
            .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn fetch(fetcher: &HttpFetcher, target: &FetchTarget, dest: &Path) -> Result<u64, FetchError> {
    fetcher.fetch(target, dest, &mut |_, _| {}, &Cancel::new())
}

#[test]
fn a_200_reply_lands_at_the_destination_after_its_sha256_matched() {
    let body = b"node archive bytes".to_vec();
    let server = {
        let body = body.clone();
        FileServer::http(move |_| Reply::Ok(body.clone()))
    };
    let lock = HostLock::parse(&format!(
        "[node]\nversion = \"1.2.3\"\nbase_url = \"{}dist/\"\n[node.artifacts.win-x64]\nfile = \"node-v1.2.3-win-x64.zip\"\nsha256 = \"{}\"\nnode = \"node.exe\"\nnpm_cli = \"npm-cli.js\"\n",
        server.base(),
        Sha256::digest(&body).iter().map(|b| format!("{b:02x}")).collect::<String>()
    ))
    .expect("host lock");
    let target = FetchTarget::node_archive(&lock, &lock.artifacts["win-x64"]).expect("target");
    let scratch = Scratch::new("ok");
    let mut seen = Vec::new();
    let bytes = fetcher(limits())
        .fetch(
            &target,
            &scratch.dest(),
            &mut |bytes, total| seen.push((bytes, total)),
            &Cancel::new(),
        )
        .expect("download");
    assert_eq!(bytes, body.len() as u64);
    assert_eq!(std::fs::read(scratch.dest()).expect("landed file"), body);
    assert_eq!(scratch.names(), ["file.tgz"], "no temp file left");
    assert_eq!(server.paths(), ["/dist/v1.2.3/node-v1.2.3-win-x64.zip"]);
    assert_eq!(
        seen.last(),
        Some(&(body.len() as u64, Some(body.len() as u64)))
    );
}

#[test]
fn a_404_is_not_retried_and_its_reason_names_the_origin_and_the_lock_entry() {
    let server = FileServer::http(|_| Reply::Status(404));
    let scratch = Scratch::new("404");
    let e = fetch(
        &fetcher(FetchLimits {
            retries: 3,
            ..limits()
        }),
        &target(&server, "pkg/-/pkg-1.0.0.tgz", b"x"),
        &scratch.dest(),
    )
    .expect_err("404");
    assert_eq!(e.failure(), &FetchFailure::Status(404));
    let origin = server.base().trim_end_matches('/').to_owned();
    assert_eq!(e.origin(), Some(origin.as_str()));
    assert_eq!(e.label(), Some("node_modules/pkg@1.0.0"));
    assert_eq!(
        e.to_string(),
        format!("node_modules/pkg@1.0.0 from {origin}: HTTP status 404")
    );
    assert_eq!(server.connections(), 1);
    assert!(scratch.names().is_empty());
}

#[test]
fn a_hash_mismatch_fails_and_leaves_no_temp_file() {
    let server = FileServer::http(|_| Reply::Ok(b"tampered".to_vec()));
    let scratch = Scratch::new("hash");
    let e = fetch(
        &fetcher(FetchLimits {
            retries: 3,
            ..limits()
        }),
        &target(&server, "x.tgz", b"pinned"),
        &scratch.dest(),
    )
    .expect_err("mismatch");
    assert_eq!(e.failure(), &FetchFailure::HashMismatch);
    assert_eq!(server.connections(), 1, "a mismatch is not retried");
    assert!(scratch.names().is_empty(), "{:?}", scratch.names());
}

#[test]
fn a_short_body_fails_and_leaves_no_temp_file() {
    let server = FileServer::http(|_| Reply::Short {
        declared: 100,
        body: vec![7; 40],
    });
    let scratch = Scratch::new("short");
    let e = fetch(
        &fetcher(limits()),
        &target(&server, "x.tgz", &[7; 100]),
        &scratch.dest(),
    )
    .expect_err("short body");
    assert!(matches!(e.failure(), FetchFailure::Network(_)), "{e}");
    assert!(scratch.names().is_empty(), "{:?}", scratch.names());
}

#[test]
fn a_refused_connection_fails() {
    let port = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        listener.local_addr().expect("addr").port()
    };
    let base = format!("http://127.0.0.1:{port}/");
    let scratch = Scratch::new("refused");
    let e = fetch(
        &fetcher(limits()),
        &FetchTarget::npm_tarball(&registry(&base), &tarball(&base, "x.tgz", b"x")),
        &scratch.dest(),
    )
    .expect_err("refused");
    assert!(matches!(e.failure(), FetchFailure::Network(_)), "{e}");
    assert!(scratch.names().is_empty());
}

#[test]
fn a_stalled_body_ends_at_the_per_read_timeout() {
    let server = FileServer::http(|_| Reply::Stall {
        declared: 100,
        head: vec![1; 10],
    });
    let scratch = Scratch::new("stall");
    let started = Instant::now();
    let e = fetch(
        &fetcher(FetchLimits {
            per_read: Duration::from_millis(300),
            ..limits()
        }),
        &target(&server, "x.tgz", &[1; 100]),
        &scratch.dest(),
    )
    .expect_err("stall");
    assert_eq!(
        e.failure(),
        &FetchFailure::Timeout("no data within the per-read timeout")
    );
    assert!(started.elapsed() < limits().total, "hang guard");
    assert!(scratch.names().is_empty());
}

#[test]
fn the_total_deadline_ends_a_download_that_keeps_trickling() {
    let server = FileServer::http(|_| Reply::Trickle {
        chunk: vec![1; 16],
        every: Duration::from_millis(20),
    });
    let scratch = Scratch::new("deadline");
    let e = fetch(
        &fetcher(FetchLimits {
            total: Duration::from_millis(400),
            retries: 3,
            ..limits()
        }),
        &target(&server, "x.tgz", b"x"),
        &scratch.dest(),
    )
    .expect_err("deadline");
    assert_eq!(
        e.failure(),
        &FetchFailure::Timeout("the total download deadline")
    );
    assert_eq!(server.connections(), 1, "the deadline is not retried");
    assert!(scratch.names().is_empty());
}

#[test]
fn a_server_error_is_tried_once_plus_the_default_three_retries() {
    let server = FileServer::http(|_| Reply::Status(503));
    let scratch = Scratch::new("retry");
    let e = fetch(
        &fetcher(FetchLimits {
            retries: FetchLimits::default().retries,
            ..limits()
        }),
        &target(&server, "x.tgz", b"x"),
        &scratch.dest(),
    )
    .expect_err("503");
    assert_eq!(e.failure(), &FetchFailure::Status(503));
    assert_eq!(server.connections(), 4);
}

#[test]
fn cancel_mid_body_ends_the_download_at_the_next_read() {
    let server = FileServer::http(|_| Reply::Trickle {
        chunk: vec![1; 16],
        every: Duration::from_millis(20),
    });
    let scratch = Scratch::new("cancel-body");
    let cancel = Cancel::new();
    let started = Instant::now();
    let e = fetcher(FetchLimits {
        per_read: Duration::from_secs(30),
        ..limits()
    })
    .fetch(
        &target(&server, "x.tgz", b"x"),
        &scratch.dest(),
        &mut |bytes, _| {
            if bytes > 0 {
                cancel.cancel();
            }
        },
        &cancel,
    )
    .expect_err("cancelled");
    assert_eq!(e.failure(), &FetchFailure::Cancelled);
    assert!(
        started.elapsed() < Duration::from_secs(30),
        "returned before the per-read bound"
    );
    assert!(scratch.names().is_empty());
}

#[test]
fn cancel_during_a_backoff_wait_returns_without_waiting_it_out() {
    let server = FileServer::http(|_| Reply::Status(503));
    let scratch = Scratch::new("cancel-backoff");
    let cancel = Cancel::new();
    let fetcher = fetcher(FetchLimits {
        retries: 3,
        // Long next to the bound below but finite: without the wake-up the wait ends here and the bound fails.
        backoff: Duration::from_secs(60),
        total: Duration::from_secs(120),
        ..limits()
    });
    let started = Instant::now();
    let e = std::thread::scope(|scope| {
        let download = scope.spawn(|| {
            fetch_with(
                &fetcher,
                &target(&server, "x.tgz", b"x"),
                &scratch.dest(),
                &cancel,
            )
        });
        assert!(
            engram_dashboard_base::testing::wait_until(Duration::from_secs(30), || cancel
                .waiters()
                == 1),
            "the backoff wait began"
        );
        cancel.cancel();
        download.join().expect("download thread")
    })
    .expect_err("cancelled");
    assert_eq!(e.failure(), &FetchFailure::Cancelled);
    assert!(
        started.elapsed() < Duration::from_secs(30),
        "woken by the cancel, not at the end of the backoff"
    );
    assert_eq!(server.connections(), 1, "no retry after the cancel");
}

fn fetch_with(
    fetcher: &HttpFetcher,
    target: &FetchTarget,
    dest: &Path,
    cancel: &Cancel,
) -> Result<u64, FetchError> {
    fetcher.fetch(target, dest, &mut |_, _| {}, cancel)
}

#[test]
fn a_redirect_to_http_is_refused_before_any_request_to_it() {
    let plain = FileServer::http(|_| Reply::Ok(b"x".to_vec()));
    let plain_url = format!("{}x.tgz", plain.base());
    let server = FileServer::https(move |_| Reply::Redirect(plain_url.clone()));
    let scratch = Scratch::new("to-http");
    let e = fetch(
        &fetcher(limits()),
        &target(&server, "x.tgz", b"x"),
        &scratch.dest(),
    )
    .expect_err("refused");
    assert_eq!(e.failure(), &FetchFailure::Redirect("to http"));
    assert_eq!(plain.connections(), 0);
}

#[test]
fn a_redirect_to_a_second_host_fails_that_file_without_a_request_to_it() {
    let second = FileServer::https(|_| Reply::Ok(b"x".to_vec()));
    // Same IP and a host name of its own: the origin is (scheme, host, port), so `localhost` is another host.
    let elsewhere = format!("https://localhost:{}/x.tgz", second.port());
    let server = {
        let elsewhere = elsewhere.clone();
        FileServer::https(move |_| Reply::Redirect(elsewhere.clone()))
    };
    let scratch = Scratch::new("second-host");
    let e = fetch(
        &fetcher(limits()),
        &target(&server, "x.tgz", b"x"),
        &scratch.dest(),
    )
    .expect_err("refused");
    assert_eq!(e.failure(), &FetchFailure::Redirect("to another origin"));
    assert_eq!(second.connections(), 0);
    assert_eq!(server.connections(), 1);
    assert!(scratch.names().is_empty());
}

#[test]
fn a_redirect_to_another_port_on_the_same_host_fails_without_a_request_to_it() {
    let second = FileServer::https(|_| Reply::Ok(b"x".to_vec()));
    let other_port = format!("{}x.tgz", second.base());
    let server = {
        let other_port = other_port.clone();
        FileServer::https(move |_| Reply::Redirect(other_port.clone()))
    };
    let scratch = Scratch::new("second-port");
    let e = fetch(
        &fetcher(limits()),
        &target(&server, "x.tgz", b"x"),
        &scratch.dest(),
    )
    .expect_err("refused");
    assert_eq!(e.failure(), &FetchFailure::Redirect("to another origin"));
    assert_eq!(second.connections(), 0);
}

/// `/hop/<n>` redirects to `/hop/<n - 1>` (relative `Location`); `/hop/0` is the file.
fn hop_server(body: &'static [u8]) -> FileServer {
    FileServer::http(move |path| {
        match path
            .strip_prefix("/hop/")
            .and_then(|n| n.parse::<usize>().ok())
        {
            Some(0) => Reply::Ok(body.to_vec()),
            Some(n) => Reply::Redirect(format!("/hop/{}", n - 1)),
            None => Reply::Status(404),
        }
    })
}

#[test]
fn five_redirects_are_followed_and_a_sixth_is_refused() {
    let server = hop_server(b"file");
    let scratch = Scratch::new("hops");
    fetch(
        &fetcher(limits()),
        &target(&server, &format!("hop/{MAX_REDIRECTS}"), b"file"),
        &scratch.dest(),
    )
    .expect("five redirects");
    assert_eq!(server.connections(), MAX_REDIRECTS + 1);

    let server = hop_server(b"file");
    let scratch = Scratch::new("too-many");
    let e = fetch(
        &fetcher(limits()),
        &target(&server, &format!("hop/{}", MAX_REDIRECTS + 1), b"file"),
        &scratch.dest(),
    )
    .expect_err("six redirects");
    assert_eq!(e.failure(), &FetchFailure::TooManyRedirects);
    assert_eq!(
        server.connections(),
        MAX_REDIRECTS + 1,
        "the seventh hop is never requested"
    );
    assert!(scratch.names().is_empty());
}

#[test]
fn an_https_download_trusts_the_fixture_ca_and_nothing_else() {
    let server = FileServer::https(|_| Reply::Ok(b"over tls".to_vec()));
    let scratch = Scratch::new("tls");
    fetch(
        &fetcher(limits()),
        &target(&server, "x.tgz", b"over tls"),
        &scratch.dest(),
    )
    .expect("https through the fixture CA");
    assert_eq!(std::fs::read(scratch.dest()).unwrap(), b"over tls");

    // The OS trust store has never heard of the fixture CA.
    let untrusting = HttpFetcher::for_tests(
        &ProxySettings::default(),
        FetchLimits {
            retries: 3,
            ..limits()
        },
        None,
    )
    .expect("fetcher");
    let scratch = Scratch::new("tls-untrusted");
    let e = fetch(
        &untrusting,
        &target(&server, "x.tgz", b"over tls"),
        &scratch.dest(),
    )
    .expect_err("an unknown issuer");
    assert_eq!(e.failure(), &FetchFailure::Tls("certificate not trusted"));
    assert_eq!(server.connections(), 2, "a TLS failure is not retried");
    assert!(scratch.names().is_empty());
}

#[test]
fn a_url_with_userinfo_and_a_query_is_not_shown_in_the_reason() {
    let server = FileServer::http(|_| Reply::Status(404));
    let base = server.base();
    let mut tarball = tarball(&base, "x.tgz", b"x");
    tarball.url = Url::parse(&format!(
        "http://user:hunter2@127.0.0.1:{}/x.tgz?token=abc",
        server.port()
    ))
    .unwrap();
    let scratch = Scratch::new("redact");
    let e = fetch(
        &fetcher(limits()),
        &FetchTarget::npm_tarball(&registry(&base), &tarball),
        &scratch.dest(),
    )
    .expect_err("refused");
    let text = e.to_string();
    assert!(
        !text.contains("hunter2") && !text.contains("user") && !text.contains("token"),
        "{text}"
    );
    assert_eq!(e.origin(), Some(base.trim_end_matches('/')));
    assert_eq!(e.failure(), &FetchFailure::Refused("carries credentials"));
    assert_eq!(server.connections(), 0);
}

#[test]
fn the_runtime_toml_proxy_wins_over_the_env_proxy() {
    let server = FileServer::http(|_| Reply::Ok(b"x".to_vec()));
    let (from_env, from_file) = (ConnectProxy::start(), ConnectProxy::start());
    let settings = ProxySettings::effective(
        &ProxySettings {
            https_proxy: Some(from_file.url()),
            no_proxy: None,
        },
        &ProxySettings {
            https_proxy: Some(from_env.url()),
            no_proxy: None,
        },
    );
    let fetcher = HttpFetcher::for_tests(&settings, limits(), None).expect("fetcher");
    let scratch = Scratch::new("proxy");
    fetch(&fetcher, &target(&server, "x.tgz", b"x"), &scratch.dest()).expect("through the proxy");
    assert_eq!((from_file.connections(), from_env.connections()), (1, 0));
    assert_eq!(server.connections(), 1);
}

#[test]
fn no_proxy_sends_a_host_around_the_proxy() {
    let server = FileServer::http(|_| Reply::Ok(b"x".to_vec()));
    let proxy = ConnectProxy::start();
    let settings = ProxySettings::effective(
        &ProxySettings {
            https_proxy: Some(proxy.url()),
            no_proxy: None,
        },
        &ProxySettings {
            https_proxy: None,
            no_proxy: Some("example.org, 127.0.0.1".into()),
        },
    );
    let fetcher = HttpFetcher::for_tests(&settings, limits(), None).expect("fetcher");
    let scratch = Scratch::new("no-proxy");
    fetch(&fetcher, &target(&server, "x.tgz", b"x"), &scratch.dest()).expect("direct");
    assert_eq!(proxy.connections(), 0);
    assert_eq!(server.connections(), 1);
}

#[test]
fn tarballs_are_fetched_once_per_url_and_integrity_under_position_names() {
    let server = FileServer::http(|path| Reply::Ok(path.as_bytes().to_vec()));
    let base = server.base();
    let a = tarball(&base, "a/-/a-1.0.0.tgz", b"/a/-/a-1.0.0.tgz");
    let b = tarball(&base, "b/-/b-1.0.0.tgz", b"/b/-/b-1.0.0.tgz");
    let mut a_again = a.clone();
    a_again.entry = "node_modules/x/node_modules/a".into();
    let scratch = Scratch::new("batch");
    let mut last = 0;
    let paths = fetcher(limits())
        .fetch_tarballs(
            &registry(&base),
            &[a, a_again, b],
            &scratch.0,
            &mut |bytes| last = bytes,
            &Cancel::new(),
        )
        .expect("batch");
    assert_eq!(
        paths,
        [scratch.0.join("0000.tgz"), scratch.0.join("0001.tgz")]
    );
    assert_eq!(scratch.names(), ["0000.tgz", "0001.tgz"]);
    assert_eq!(server.connections(), 2);
    assert_eq!(last, 32, "progress counts the whole batch");
}

#[test]
fn the_tarball_caps_stop_a_batch() {
    let server = FileServer::http(|_| Reply::Ok(vec![1; 8]));
    let base = server.base();
    let tarballs = [
        tarball(&base, "a.tgz", &[1; 8]),
        tarball(&base, "b.tgz", &[1; 8]),
    ];
    let scratch = Scratch::new("count-cap");
    let e = fetcher(FetchLimits {
        max_tarballs: 1,
        ..limits()
    })
    .fetch_tarballs(
        &registry(&base),
        &tarballs,
        &scratch.0,
        &mut |_| {},
        &Cancel::new(),
    )
    .expect_err("count cap");
    assert_eq!(
        e.failure(),
        &FetchFailure::TooManyTarballs { found: 2, max: 1 }
    );
    assert_eq!(server.connections(), 0, "refused before any request");

    let scratch = Scratch::new("byte-cap");
    let e = fetcher(FetchLimits {
        max_tarball_bytes: 12,
        ..limits()
    })
    .fetch_tarballs(
        &registry(&base),
        &tarballs,
        &scratch.0,
        &mut |_| {},
        &Cancel::new(),
    )
    .expect_err("byte cap");
    assert_eq!(e.failure(), &FetchFailure::TooLarge(4));
    assert_eq!(
        scratch.names(),
        ["0000.tgz"],
        "the second file left no temp file"
    );
}

#[test]
fn a_cancel_from_the_progress_callback_starts_no_further_read() {
    let body = vec![3u8; 100];
    let server = {
        let body = body.clone();
        FileServer::http(move |_| Reply::Ok(body.clone()))
    };
    let scratch = Scratch::new("cancel-last");
    let cancel = Cancel::new();
    let fetcher = fetcher(limits());
    let mut reads_at_cancel = None;
    let e = fetcher
        .fetch(
            &target(&server, "x.tgz", &body),
            &scratch.dest(),
            &mut |bytes, total| {
                if Some(bytes) == total {
                    reads_at_cancel = Some(fetcher.reads_started());
                    cancel.cancel();
                }
            },
            &cancel,
        )
        .expect_err("cancelled");
    assert_eq!(e.failure(), &FetchFailure::Cancelled);
    assert_eq!(
        Some(fetcher.reads_started()),
        reads_at_cancel,
        "the read that would see the end was never started"
    );
    assert!(scratch.names().is_empty(), "{:?}", scratch.names());
}

#[test]
fn a_body_without_a_length_is_stopped_at_the_size_cap() {
    let server = FileServer::http(|_| Reply::Unsized(vec![1; 40]));
    let base = server.base();
    let scratch = Scratch::new("unsized-cap");
    let e = fetcher(FetchLimits {
        max_tarball_bytes: 16,
        ..limits()
    })
    .fetch_tarballs(
        &registry(&base),
        &[tarball(&base, "a.tgz", &[1; 40])],
        &scratch.0,
        &mut |_| {},
        &Cancel::new(),
    )
    .expect_err("over the cap");
    assert_eq!(e.failure(), &FetchFailure::TooLarge(16));
    assert!(scratch.names().is_empty(), "{:?}", scratch.names());
}

#[test]
fn a_token_in_the_path_is_not_echoed() {
    let server = FileServer::http(|_| Reply::Status(404));
    let base = server.base();
    let token = "t0k3n".repeat(20);
    let scratch = Scratch::new("path-token");
    let e = fetch(
        &fetcher(limits()),
        &target(&server, &format!("{token}/x.tgz"), b"x"),
        &scratch.dest(),
    )
    .expect_err("404");
    assert!(!e.to_string().contains(&token), "{e}");
    assert_eq!(e.origin(), Some(base.trim_end_matches('/')));
}

#[test]
fn an_https_download_goes_through_the_connect_proxy_with_tls_inside_the_tunnel() {
    let server = FileServer::https(|_| Reply::Ok(b"tunnelled".to_vec()));
    let proxy = ConnectProxy::start();
    let settings = ProxySettings {
        https_proxy: Some(proxy.url()),
        no_proxy: None,
    };
    let fetcher = HttpFetcher::for_tests(&settings, limits(), Some(TEST_CA_DER)).expect("fetcher");
    let scratch = Scratch::new("proxy-tls");
    fetch(
        &fetcher,
        &target(&server, "x.tgz", b"tunnelled"),
        &scratch.dest(),
    )
    .expect("https through the proxy");
    assert_eq!((proxy.connections(), server.connections()), (1, 1));
    assert_eq!(std::fs::read(scratch.dest()).unwrap(), b"tunnelled");
}

#[test]
fn a_proxy_that_refuses_the_tunnel_is_not_retried() {
    let server = FileServer::http(|_| Reply::Ok(b"x".to_vec()));
    let proxy = ConnectProxy::refusing(407);
    let settings = ProxySettings {
        https_proxy: Some(proxy.url()),
        no_proxy: None,
    };
    let fetcher = HttpFetcher::for_tests(
        &settings,
        FetchLimits {
            retries: 3,
            ..limits()
        },
        None,
    )
    .expect("fetcher");
    let scratch = Scratch::new("proxy-407");
    let e = fetch(&fetcher, &target(&server, "x.tgz", b"x"), &scratch.dest()).expect_err("refused");
    assert_eq!(
        e.failure(),
        &FetchFailure::Network("the proxy refused the tunnel (HTTP 407)".into())
    );
    assert_eq!(proxy.connections(), 1, "a wrong password is tried once");
    assert_eq!(server.connections(), 0);
}

#[test]
fn a_cancel_while_the_end_of_the_body_is_awaited_does_not_let_the_file_land() {
    let body = vec![5u8; 100];
    let gate = Gate::default();
    let server = {
        let (body, gate) = (body.clone(), gate.clone());
        FileServer::http(move |_| Reply::Hold {
            body: body.clone(),
            gate: gate.clone(),
        })
    };
    let scratch = Scratch::new("cancel-at-end");
    let cancel = Cancel::new();
    let reads_when_full = AtomicUsize::new(usize::MAX);
    let fetcher = fetcher(limits());
    let e = std::thread::scope(|scope| {
        let download = scope.spawn(|| {
            fetcher.fetch(
                &target(&server, "x.tgz", &body),
                &scratch.dest(),
                &mut |bytes, _| {
                    if bytes as usize == body.len() {
                        reads_when_full.store(fetcher.reads_started(), Ordering::SeqCst);
                    }
                },
                &cancel,
            )
        });
        // Every byte is in and the server holds the connection open: once one more read has begun, past its pre-read
        //   check, the download is in the read that will see the end — only the check after that read can stop it.
        assert!(
            engram_dashboard_base::testing::wait_until(Duration::from_secs(30), || {
                let full = reads_when_full.load(Ordering::SeqCst);
                full != usize::MAX && fetcher.reads_started() > full
            }),
            "the end-of-body read began"
        );
        cancel.cancel();
        gate.open();
        download.join().expect("download thread")
    })
    .expect_err("cancelled");
    assert_eq!(e.failure(), &FetchFailure::Cancelled);
    assert!(scratch.names().is_empty(), "{:?}", scratch.names());
}

#[test]
fn a_proxy_that_closes_without_a_reply_is_retried() {
    let server = FileServer::http(|_| Reply::Ok(b"x".to_vec()));
    let proxy = ConnectProxy::silent();
    let settings = ProxySettings {
        https_proxy: Some(proxy.url()),
        no_proxy: None,
    };
    let fetcher = HttpFetcher::for_tests(
        &settings,
        FetchLimits {
            retries: 3,
            ..limits()
        },
        None,
    )
    .expect("fetcher");
    let scratch = Scratch::new("proxy-silent");
    fetch(&fetcher, &target(&server, "x.tgz", b"x"), &scratch.dest()).expect_err("no tunnel");
    assert_eq!(proxy.connections(), 4, "tried once plus three retries");
    assert_eq!(server.connections(), 0);
}

#[test]
fn a_proxy_5xx_is_retried() {
    let server = FileServer::http(|_| Reply::Ok(b"x".to_vec()));
    let proxy = ConnectProxy::refusing(503);
    let settings = ProxySettings {
        https_proxy: Some(proxy.url()),
        no_proxy: None,
    };
    let fetcher = HttpFetcher::for_tests(
        &settings,
        FetchLimits {
            retries: 3,
            ..limits()
        },
        None,
    )
    .expect("fetcher");
    let scratch = Scratch::new("proxy-503");
    let e = fetch(&fetcher, &target(&server, "x.tgz", b"x"), &scratch.dest()).expect_err("503");
    assert_eq!(
        e.failure(),
        &FetchFailure::Network("the proxy refused the tunnel (HTTP 503)".into())
    );
    assert_eq!(proxy.connections(), 4, "tried once plus three retries");
}
