//! The runtime store's downloader (ADR-0469): one GET of a pinned file into a destination path, hashed while it streams.
//!
//! - TLS: rustls with the ring provider handed to this client (no process-wide default) and the OS trust store
//!   (`RootCerts::PlatformVerifier`); ureq takes `https` only.
//! - Redirects are followed here, not by ureq: every hop, the first included, must be `https` and on the target's
//!   expected origin (scheme, host and effective port) before it is requested, and at most [`MAX_REDIRECTS`] are followed.
//! - Bounds ([`FetchLimits`]): name resolution, connect, sending the request, receiving the reply headers and each read
//!   or write have their own timeout, and one deadline covers the whole download, retries and backoff waits included.
//!   A [`Cancel`] is checked right before each blocking or side-effecting step (each request, each body read, creating
//!   the temp file, the rename that publishes) and right after each body read. A call already blocked in ureq is not
//!   interrupted. With the default limits, 30 s bounds each I/O wait (one read or write on the connection); one request
//!   (resolve 10 s + connect 30 s + send 30 s + headers 30 s) can run up to 100 s before the first cancel check; and a body
//!   read that keeps making transport progress without yielding data (chunk framing, say) is bounded only by the
//!   remaining total deadline. The store runs this on a detached worker that never holds process exit, so these are
//!   documented bounds, not hangs.
//! - A failure leaves neither the destination nor the temp file behind; the destination appears only after its hash matched.
//! - An error or a log line never shows a URL path, query or a server's `Location`: it names the target's origin
//!   (`scheme://host[:port]`) and the label the caller's validated lock gave it ([`FetchTarget::label`]).
//!
//! Caller's part: the destination's folder exists, and nothing else writes there during a download.
// ADR-0469

use std::collections::HashSet;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use engram_dashboard_platform::fs::rename_no_replace;
use sha2::{Digest, Sha256, Sha512};
use ureq::config::Config;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
use ureq::{Agent, Proxy, ProxyProtocol};
use url::{Origin, Url};

use super::cancel::Cancel;
use super::lock::{is_loopback_ip, HostLock, NodeArtifact, Registry, Tarball};

/// The most redirects one download follows; one more is refused.
pub const MAX_REDIRECTS: usize = 5;

/// The largest Node.js archive the store downloads. The pinned 24.x archives are about 30 MB (Windows zip) to 50 MB
/// (Linux tar.gz); the cap only stops a server that never ends its body.
pub const MAX_NODE_ARCHIVE_BYTES: u64 = 256 * 1024 * 1024;

/// The most tarballs one adapter install downloads, after duplicates are dropped — about ten times the built-in adapters'
/// largest lock (107 tarballs).
pub const MAX_TARBALLS: usize = 1000;

/// The most bytes one adapter install's tarballs may add up to — the built-in adapters unpack to 70 MB and 18 MB, and their
/// compressed tarballs are smaller.
pub const MAX_TARBALL_BYTES: u64 = 256 * 1024 * 1024;

/// The hash a download must match: a host lock's SHA-256 (Node.js archives) or an npm lock's sha512 integrity (tarballs).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Integrity {
    Sha256([u8; 32]),
    Sha512([u8; 64]),
}

/// One pinned file: where it is, the origin every hop must stay on, what errors call it, its hash and its size cap.
/// `Debug` shows only the origin and the label.
#[derive(Clone, PartialEq, Eq)]
pub struct FetchTarget {
    url: Url,
    origin: Origin,
    label: String,
    integrity: Integrity,
    max_bytes: u64,
}

impl FetchTarget {
    /// `<base_url>v<version>/<file>` on the base URL's origin.
    pub fn node_archive(
        lock: &HostLock,
        artifact: &NodeArtifact,
    ) -> Result<FetchTarget, FetchError> {
        let mut url = lock.base_url.clone();
        // Pushed as path segments, never `Url::join`: a segment's `/`, `?`, `#` or `..` is escaped instead of read as
        //   path or query syntax.
        url.path_segments_mut()
            .map_err(|()| FetchError {
                origin: Some(lock.base_url.origin().ascii_serialization()),
                label: Some(shown_label(&artifact.file)),
                failure: FetchFailure::Refused("the base URL takes no path"),
            })?
            .pop_if_empty()
            .push(&format!("v{}", lock.version))
            .push(&artifact.file);
        Ok(FetchTarget {
            origin: lock.base_url.origin(),
            url,
            label: shown_label(&artifact.file),
            integrity: Integrity::Sha256(artifact.sha256),
            max_bytes: MAX_NODE_ARCHIVE_BYTES,
        })
    }

    /// The tarball's lock URL on the registry's origin, labelled `<entry path>@<version>`. Its size cap is the install's
    /// whole tarball budget until [`HttpFetcher::fetch_tarballs`] narrows it.
    pub fn npm_tarball(registry: &Registry, tarball: &Tarball) -> FetchTarget {
        FetchTarget {
            url: tarball.url.clone(),
            origin: registry.url().origin(),
            label: shown_label(&format!("{}@{}", tarball.entry, tarball.version)),
            integrity: Integrity::Sha512(tarball.sha512),
            max_bytes: MAX_TARBALL_BYTES,
        }
    }

    pub fn url(&self) -> &Url {
        &self.url
    }

    /// What errors and logs call this file: the Node.js archive's file name or `<npm entry path>@<version>`, through
    /// [`shown_label`] — so plain ASCII of a fixed charset, at most [`MAX_LABEL`] characters, whatever the lock held.
    pub fn label(&self) -> &str {
        &self.label
    }

    /// The expected origin as `scheme://host[:port]`.
    fn origin_text(&self) -> String {
        self.origin.ascii_serialization()
    }
}

impl std::fmt::Debug for FetchTarget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FetchTarget")
            .field("origin", &self.origin_text())
            .field("label", &self.label)
            .finish_non_exhaustive()
    }
}

/// The most characters of a label an error or log line shows.
pub const MAX_LABEL: usize = 96;

/// A label as diagnostics may show it: `(not shown)` unless every character is ASCII `A-Z a-z 0-9 - _ . @ / + ~`, then at
/// most [`MAX_LABEL`] characters with `…` when cut. Enforced here rather than trusted from the lock parser.
// ADR-0469
fn shown_label(raw: &str) -> String {
    let plain = !raw.is_empty()
        && raw.chars().all(|c| {
            c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '@' | '/' | '+' | '~')
        });
    if !plain {
        return "(not shown)".to_owned();
    }
    if raw.len() > MAX_LABEL {
        format!("{}…", &raw[..MAX_LABEL - 1])
    } else {
        raw.to_owned()
    }
}

/// The waits of one download. [`Default`] = production: resolve 10 s, connect 30 s, sending the request 30 s, the reply
/// headers 30 s, each read or write 30 s, the whole download 15 min, 3 retries (cargo's `net.retry`) after waits of 1 s,
/// 2 s and 4 s, and the tarball caps above.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FetchLimits {
    pub resolve: Duration,
    pub connect: Duration,
    /// Sending the request line and headers.
    pub send_request: Duration,
    /// From the request sent to the reply headers received.
    pub recv_response: Duration,
    /// Each read or write on the connection.
    pub per_read: Duration,
    /// From the first request to the last byte, across retries and backoff waits.
    pub total: Duration,
    pub retries: u32,
    /// The first backoff wait; each later one doubles.
    pub backoff: Duration,
    pub max_tarballs: usize,
    pub max_tarball_bytes: u64,
}

impl Default for FetchLimits {
    fn default() -> FetchLimits {
        FetchLimits {
            resolve: Duration::from_secs(10),
            connect: Duration::from_secs(30),
            send_request: Duration::from_secs(30),
            recv_response: Duration::from_secs(30),
            per_read: Duration::from_secs(30),
            total: Duration::from_secs(15 * 60),
            retries: 3,
            backoff: Duration::from_secs(1),
            max_tarballs: MAX_TARBALLS,
            max_tarball_bytes: MAX_TARBALL_BYTES,
        }
    }
}

/// The proxy the downloader goes through. A `runtime.toml` value wins over the same value from the environment
/// ([`ProxySettings::effective`], ADR-0469 decision 6); with no `https_proxy` the downloader connects directly. `Debug`
/// shows only the proxy's origin (`scheme://host[:port]`), never its user name or password, and the number of
/// `no_proxy` entries.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct ProxySettings {
    /// A proxy URL: `http://` or `https://` (a CONNECT proxy), optionally with `user:password@`.
    pub https_proxy: Option<String>,
    /// Comma-separated entries, matched by ureq against the target's host name only (letter case ignored): `*` matches
    /// every host; an entry starting with `.` or `*` matches hosts ending in the rest (`.example.com` and
    /// `*.example.com` match subdomains only, `*example.com` also `example.com` itself and `badexample.com`); an entry
    /// ending in `.` or `*` matches hosts starting with the rest; anything else matches that exact host only, not its
    /// subdomains. A `host:port` or CIDR entry never matches.
    pub no_proxy: Option<String>,
}

impl std::fmt::Debug for ProxySettings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let proxy = self
            .https_proxy
            .as_deref()
            .map(|raw| match Url::parse(raw.trim()) {
                Ok(url) if url.has_host() => url.origin().ascii_serialization(),
                _ => "(not shown)".to_owned(),
            });
        let no_proxy = self
            .no_proxy
            .as_deref()
            .map(|list| list.split(',').filter(|e| !e.trim().is_empty()).count());
        f.debug_struct("ProxySettings")
            .field("https_proxy", &proxy)
            .field("no_proxy_entries", &no_proxy)
            .finish()
    }
}

impl ProxySettings {
    /// This process's environment: `https_proxy` / `HTTPS_PROXY`, else `all_proxy` / `ALL_PROXY`; `no_proxy` / `NO_PROXY`.
    /// A value that is empty or only spaces counts as unset.
    pub fn from_env() -> ProxySettings {
        ProxySettings::from_lookup(|name| std::env::var(name).ok())
    }

    /// [`ProxySettings::from_env`] over `lookup` instead of the process environment.
    pub fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> ProxySettings {
        let first = |names: &[&str]| {
            names
                .iter()
                .filter_map(|name| lookup(name))
                .find(|value| !value.trim().is_empty())
        };
        ProxySettings {
            https_proxy: first(&["https_proxy", "HTTPS_PROXY", "all_proxy", "ALL_PROXY"]),
            no_proxy: first(&["no_proxy", "NO_PROXY"]),
        }
    }

    /// Each value of `file` (`runtime.toml`), else the same value of `env`.
    pub fn effective(file: &ProxySettings, env: &ProxySettings) -> ProxySettings {
        ProxySettings {
            https_proxy: file.https_proxy.clone().or_else(|| env.https_proxy.clone()),
            no_proxy: file.no_proxy.clone().or_else(|| env.no_proxy.clone()),
        }
    }
}

/// A download that did not land, named by the target's origin and label (never its URL path).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub struct FetchError {
    origin: Option<String>,
    label: Option<String>,
    failure: FetchFailure,
}

impl FetchError {
    fn new(target: &FetchTarget, failure: FetchFailure) -> FetchError {
        FetchError {
            origin: Some(target.origin_text()),
            label: Some(target.label.clone()),
            failure,
        }
    }

    /// A failure of `target` as a fake downloader reports it.
    #[cfg(feature = "test-support")]
    pub fn for_tests(target: &FetchTarget, failure: FetchFailure) -> FetchError {
        FetchError::new(target, failure)
    }

    /// A download of `target` refused before any request — what a fetcher that allows none answers (the bundle builder's
    /// self-check, ADR-0516).
    pub fn refused(target: &FetchTarget, why: &'static str) -> FetchError {
        FetchError::new(target, FetchFailure::Refused(why))
    }

    fn unowned(failure: FetchFailure) -> FetchError {
        FetchError {
            origin: None,
            label: None,
            failure,
        }
    }

    /// The target's origin, `scheme://host[:port]`; `None` for a failure no single file owns (a proxy setting, a tarball
    /// count).
    pub fn origin(&self) -> Option<&str> {
        self.origin.as_deref()
    }

    /// The target's [`FetchTarget::label`]; `None` as for [`FetchError::origin`].
    pub fn label(&self) -> Option<&str> {
        self.label.as_deref()
    }

    pub fn failure(&self) -> &FetchFailure {
        &self.failure
    }
}

impl std::fmt::Display for FetchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match (&self.label, &self.origin) {
            (Some(label), Some(origin)) => write!(f, "{label} from {origin}: {}", self.failure),
            _ => write!(f, "{}", self.failure),
        }
    }
}

/// Why a download failed. No variant carries text a server, a proxy or a setting chose.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FetchFailure {
    #[error("HTTP status {0}")]
    Status(u16),
    /// A fixed phrase or an I/O error kind ("connection refused", "unexpected end of file").
    #[error("{0}")]
    Network(String),
    #[error("timed out: {0}")]
    Timeout(&'static str),
    /// A fixed phrase for the kind of TLS failure; never the certificate's own text.
    #[error("TLS: {0}")]
    Tls(&'static str),
    #[error("the bytes do not match the pinned hash")]
    HashMismatch,
    #[error("larger than {0} bytes")]
    TooLarge(u64),
    /// The target URL itself is not one this downloader requests.
    #[error("refused: {0}")]
    Refused(&'static str),
    /// A redirect this download does not follow — the kind of hop, never its URL.
    #[error("a redirect {0} was refused")]
    Redirect(&'static str),
    #[error("more than {MAX_REDIRECTS} redirects")]
    TooManyRedirects,
    #[error("cancelled")]
    Cancelled,
    /// Writing or renaming the local file: the I/O error's kind.
    #[error("local file: {0}")]
    Local(String),
    #[error("proxy setting: {0}")]
    Proxy(&'static str),
    #[error("{found} tarballs; at most {max}")]
    TooManyTarballs { found: usize, max: usize },
}

/// The ureq client and the waits it runs with. `Debug` leaves out the ureq agent, whose own `Debug` prints its proxy.
#[derive(Clone)]
pub struct HttpFetcher {
    agent: Agent,
    limits: FetchLimits,
    /// The test-support seam: `http` on a loopback IP passes the hop check when the target itself is `http`.
    allow_loopback_http: bool,
    /// Body reads begun so far — lets a test cancel while a read is in progress.
    #[cfg(feature = "test-support")]
    reads_started: Arc<std::sync::atomic::AtomicUsize>,
}

impl std::fmt::Debug for HttpFetcher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HttpFetcher")
            .field("limits", &self.limits)
            .field("allow_loopback_http", &self.allow_loopback_http)
            .finish_non_exhaustive()
    }
}

impl HttpFetcher {
    /// The production client: [`production_config`] with the default [`FetchLimits`].
    pub fn new(proxy: &ProxySettings) -> Result<HttpFetcher, FetchError> {
        Ok(HttpFetcher {
            agent: production_config(proxy)?.new_agent(),
            limits: FetchLimits::default(),
            allow_loopback_http: false,
            #[cfg(feature = "test-support")]
            reads_started: Default::default(),
        })
    }

    /// The tests' client: `limits` of the test's choosing, `http` on a loopback IP allowed, and the server certificate
    /// checked against `ca_der` (a DER certificate) instead of the OS trust store when one is given.
    // ADR-0469: the http and trust-anchor seams exist only under `test-support`, which no production graph turns on.
    #[cfg(feature = "test-support")]
    pub fn for_tests(
        proxy: &ProxySettings,
        limits: FetchLimits,
        ca_der: Option<&[u8]>,
    ) -> Result<HttpFetcher, FetchError> {
        let roots = match ca_der {
            Some(der) => {
                RootCerts::new_with_certs(&[ureq::tls::Certificate::from_der(der).to_owned()])
            }
            None => RootCerts::PlatformVerifier,
        };
        Ok(HttpFetcher {
            agent: agent_config(build_proxy(proxy)?, &limits, roots, false).new_agent(),
            limits,
            allow_loopback_http: true,
            reads_started: Default::default(),
        })
    }

    /// How many body reads this client (and its clones) has begun.
    #[cfg(feature = "test-support")]
    pub fn reads_started(&self) -> usize {
        self.reads_started.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Downloads `target` to `dest` (through `<dest>.part` beside it) and returns its size. `progress` gets the bytes
    /// so far and the announced length after each read. Retries a network failure, a timeout other than the total
    /// deadline, and HTTP 408, 429 and 5xx; nothing else.
    pub fn fetch(
        &self,
        target: &FetchTarget,
        dest: &Path,
        progress: &mut dyn FnMut(u64, Option<u64>),
        cancel: &Cancel,
    ) -> Result<u64, FetchError> {
        let deadline = Instant::now() + self.limits.total;
        let mut backoff = self.limits.backoff;
        let mut retries = 0;
        loop {
            let failure = match self.attempt(target, dest, deadline, progress, cancel) {
                Ok(bytes) => {
                    tracing::debug!(origin = %target.origin_text(), file = %target.label, bytes, "runtime download done");
                    return Ok(bytes);
                }
                Err(Failed::Retry(failure)) if retries < self.limits.retries => failure,
                Err(Failed::Retry(failure) | Failed::Final(failure)) => {
                    return Err(FetchError::new(target, failure))
                }
            };
            retries += 1;
            tracing::warn!(origin = %target.origin_text(), file = %target.label, retry = retries, "runtime download failed; retrying: {failure}");
            let left = deadline.saturating_duration_since(Instant::now());
            if cancel.wait(backoff.min(left)) {
                return Err(FetchError::new(target, FetchFailure::Cancelled));
            }
            if backoff >= left {
                return Err(FetchError::new(target, total_deadline()));
            }
            backoff = backoff.saturating_mul(2);
        }
    }

    /// Downloads an adapter install's tarballs into `dir` and returns their paths in the order given. An entry repeating
    /// an earlier one's URL and integrity is downloaded once. The count cap is checked before any request; the byte cap
    /// shrinks with each file. `progress` gets the bytes of the whole batch so far.
    pub fn fetch_tarballs(
        &self,
        registry: &Registry,
        tarballs: &[Tarball],
        dir: &Path,
        progress: &mut dyn FnMut(u64),
        cancel: &Cancel,
    ) -> Result<Vec<PathBuf>, FetchError> {
        let mut seen = HashSet::new();
        let unique: Vec<&Tarball> = tarballs
            .iter()
            .filter(|t| seen.insert((t.url.as_str(), t.sha512)))
            .collect();
        if unique.len() > self.limits.max_tarballs {
            return Err(FetchError::unowned(FetchFailure::TooManyTarballs {
                found: unique.len(),
                max: self.limits.max_tarballs,
            }));
        }
        let mut paths = Vec::with_capacity(unique.len());
        let mut done = 0u64;
        for (index, tarball) in unique.into_iter().enumerate() {
            let mut target = FetchTarget::npm_tarball(registry, tarball);
            target.max_bytes = self.limits.max_tarball_bytes - done;
            // ADR-0469: the local name is the position, never the URL's last segment or the entry path — both come from the
            //   lock and could name another file in this folder.
            let path = dir.join(format!("{index:04}.tgz"));
            done += self.fetch(
                &target,
                &path,
                &mut |bytes, _| progress(done + bytes),
                cancel,
            )?;
            paths.push(path);
        }
        Ok(paths)
    }

    fn attempt(
        &self,
        target: &FetchTarget,
        dest: &Path,
        deadline: Instant,
        progress: &mut dyn FnMut(u64, Option<u64>),
        cancel: &Cancel,
    ) -> Result<u64, Failed> {
        let response = self.request(target, deadline, cancel)?;
        let total = response.body().content_length();
        if total.is_some_and(|total| total > target.max_bytes) {
            return Err(Failed::Final(FetchFailure::TooLarge(target.max_bytes)));
        }
        let mut body = response.into_body().into_reader();
        let part = PartFile::new(dest)?;
        go_on(cancel)?;
        // Declared after `part`, so an early return closes the file before `part` removes it (Windows cannot remove an
        //   open file).
        let mut file = part.create()?;
        let mut hasher = Hasher::new(&target.integrity);
        let mut buf = vec![0u8; 64 * 1024];
        let mut bytes = 0u64;
        loop {
            // Before each read: a cancel (from the progress callback, say) never starts another blocking read.
            if cancel.is_cancelled() {
                return Err(Failed::Final(FetchFailure::Cancelled));
            }
            #[cfg(feature = "test-support")]
            self.reads_started
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let result = body.read(&mut buf);
            // And after it, the last one too: a cancel that arrived while the read was blocked — waiting for the end of the
            //   body included — must not let the file land, and is the reason when the read failed.
            if cancel.is_cancelled() {
                return Err(Failed::Final(FetchFailure::Cancelled));
            }
            let read = match result {
                Ok(read) => read,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(classify(ureq::Error::from(e))),
            };
            if Instant::now() >= deadline {
                return Err(Failed::Final(total_deadline()));
            }
            if read == 0 {
                break;
            }
            bytes += read as u64;
            if bytes > target.max_bytes {
                return Err(Failed::Final(FetchFailure::TooLarge(target.max_bytes)));
            }
            hasher.update(&buf[..read]);
            file.write_all(&buf[..read]).map_err(local)?;
            progress(bytes, total);
        }
        if !hasher.matches(&target.integrity) {
            return Err(Failed::Final(FetchFailure::HashMismatch));
        }
        // Closed before the rename: Windows refuses to rename a file this process still holds open.
        drop(file);
        // The last check: after the rename the file is published, and a cancel can no longer take it back.
        go_on(cancel)?;
        part.land(dest)?;
        Ok(bytes)
    }

    /// GETs the target, following redirects that pass [`HttpFetcher::check_hop`], up to the first non-redirect reply,
    /// which must be 200.
    fn request(
        &self,
        target: &FetchTarget,
        deadline: Instant,
        cancel: &Cancel,
    ) -> Result<ureq::http::Response<ureq::Body>, Failed> {
        let mut url = target.url.clone();
        self.check_hop(&url, &target.origin)
            .map_err(|hop| Failed::Final(FetchFailure::Refused(hop.as_target())))?;
        let mut redirects = 0;
        loop {
            if cancel.is_cancelled() {
                return Err(Failed::Final(FetchFailure::Cancelled));
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(Failed::Final(total_deadline()));
            }
            let response = self
                .agent
                .get(url.as_str())
                .config()
                .timeout_global(Some(left))
                .build()
                .call()
                .map_err(classify)?;
            let status = response.status().as_u16();
            match status {
                200 => return Ok(response),
                301 | 302 | 303 | 307 | 308 => {}
                408 | 429 | 500..=599 => return Err(Failed::Retry(FetchFailure::Status(status))),
                _ => return Err(Failed::Final(FetchFailure::Status(status))),
            }
            if redirects == MAX_REDIRECTS {
                return Err(Failed::Final(FetchFailure::TooManyRedirects));
            }
            redirects += 1;
            // `join` here resolves a relative `Location` the way RFC 9110 says; the hop check below decides on the result.
            //   Neither the `Location` nor the URL it gives is ever shown: they are the server's text.
            let next = response
                .headers()
                .get(ureq::http::header::LOCATION)
                .and_then(|value| value.to_str().ok())
                .and_then(|location| url.join(location).ok())
                .ok_or(Failed::Final(FetchFailure::Network(
                    "a redirect without a usable Location".into(),
                )))?;
            self.check_hop(&next, &target.origin)
                .map_err(|hop| Failed::Final(FetchFailure::Redirect(hop.as_redirect())))?;
            url = next;
        }
    }

    /// A URL this download may request: `https` (or, under the test seam, `http` on a loopback IP when the expected origin
    /// is `http` too), on `origin`, and without credentials.
    // ADR-0469: checked before the request, so a refused hop gets none.
    fn check_hop(&self, hop: &Url, origin: &Origin) -> Result<(), BadHop> {
        let scheme_ok = match hop.scheme() {
            "https" => true,
            "http" => {
                self.allow_loopback_http
                    && is_loopback_ip(hop)
                    && matches!(origin, Origin::Tuple(scheme, _, _) if scheme == "http")
            }
            _ => false,
        };
        if !scheme_ok {
            return Err(BadHop::NotHttps);
        }
        if hop.origin() != *origin {
            return Err(BadHop::OtherOrigin);
        }
        if !hop.username().is_empty() || hop.password().is_some() {
            return Err(BadHop::Credentials);
        }
        Ok(())
    }
}

/// Why [`HttpFetcher::check_hop`] refused a URL.
enum BadHop {
    NotHttps,
    /// Another scheme, host or effective port.
    OtherOrigin,
    Credentials,
}

impl BadHop {
    /// For the target URL itself.
    fn as_target(&self) -> &'static str {
        match self {
            BadHop::NotHttps => "not https",
            BadHop::OtherOrigin => "not on the expected origin",
            BadHop::Credentials => "carries credentials",
        }
    }

    /// For a redirect: `a redirect <this> was refused`.
    fn as_redirect(&self) -> &'static str {
        match self {
            BadHop::NotHttps => "to http",
            BadHop::OtherOrigin => "to another origin",
            BadHop::Credentials => "to a URL with credentials",
        }
    }
}

/// The production ureq configuration — the TLS, redirect and proxy choices ADR-0469 decision 4 makes, with the default
/// [`FetchLimits`].
fn production_config(proxy: &ProxySettings) -> Result<Config, FetchError> {
    Ok(agent_config(
        build_proxy(proxy)?,
        &FetchLimits::default(),
        RootCerts::PlatformVerifier,
        true,
    ))
}

fn agent_config(
    proxy: Option<Proxy>,
    limits: &FetchLimits,
    roots: RootCerts,
    https_only: bool,
) -> Config {
    // ADR-0469: ring is handed to this client only; installing it as rustls' process-wide default would also change
    //   every other rustls user in the process.
    let tls = TlsConfig::builder()
        .provider(TlsProvider::Rustls)
        .root_certs(roots)
        .unversioned_rustls_crypto_provider(Arc::new(ring_provider()))
        .build();
    Config::builder()
        .https_only(https_only)
        // ADR-0469: redirects are followed by `HttpFetcher::request`, which checks each hop before requesting it.
        .max_redirects(0)
        .http_status_as_error(false)
        // Set even when `None`: ureq would otherwise read the proxy environment variables itself.
        .proxy(proxy)
        .tls_config(tls)
        .timeout_resolve(Some(limits.resolve))
        .timeout_connect(Some(limits.connect))
        .timeout_send_request(Some(limits.send_request))
        .timeout_recv_response(Some(limits.recv_response))
        .timeout_per_read(Some(limits.per_read))
        .timeout_per_write(Some(limits.per_read))
        .build()
}

/// rustls 0.23.48 deprecates its ring provider for lacking post-quantum key exchange; the one that has it, aws-lc-rs, is a
/// C/cmake build ADR-0469 rejects. So the TLS 1.3 key exchange here is classical (X25519, P-256, P-384).
#[allow(deprecated)]
fn ring_provider() -> rustls::crypto::CryptoProvider {
    rustls::crypto::ring::default_provider()
}

/// The ureq proxy for `settings`, or `None` without `https_proxy`. A value that is not an `http`/`https` proxy URL is
/// an error rather than a direct connection; the error does not repeat the value (it may hold a password).
fn build_proxy(settings: &ProxySettings) -> Result<Option<Proxy>, FetchError> {
    let refuse = |why| FetchError::unowned(FetchFailure::Proxy(why));
    let Some(raw) = settings.https_proxy.as_deref() else {
        return Ok(None);
    };
    let parsed = Proxy::new(raw.trim()).map_err(|_| refuse("https_proxy is not a proxy URL"))?;
    let protocol = parsed.protocol();
    if !matches!(protocol, ProxyProtocol::Http | ProxyProtocol::Https) {
        return Err(refuse(
            "a SOCKS proxy is not supported; use an http or https proxy",
        ));
    }
    // Rebuilt through the builder because only the builder takes `no_proxy` entries.
    let mut builder = Proxy::builder(protocol)
        .host(parsed.host())
        .port(parsed.port());
    if let Some(user) = parsed.username() {
        builder = builder.username(user);
    }
    if let Some(password) = parsed.password() {
        builder = builder.password(password);
    }
    for entry in settings
        .no_proxy
        .iter()
        .flat_map(|list| list.split(','))
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
    {
        builder = builder.no_proxy(entry);
    }
    builder
        .build()
        .map(Some)
        .map_err(|_| refuse("https_proxy is not a proxy URL"))
}

/// An attempt's failure, and whether another attempt may help.
enum Failed {
    Retry(FetchFailure),
    Final(FetchFailure),
}

fn go_on(cancel: &Cancel) -> Result<(), Failed> {
    if cancel.is_cancelled() {
        Err(Failed::Final(FetchFailure::Cancelled))
    } else {
        Ok(())
    }
}

fn total_deadline() -> FetchFailure {
    FetchFailure::Timeout("the total download deadline")
}

fn local(e: io::Error) -> Failed {
    Failed::Final(FetchFailure::Local(e.kind().to_string()))
}

/// A ureq error as a failure with fixed text — ureq's own messages can quote the URL or the proxy's reply.
fn classify(e: ureq::Error) -> Failed {
    use ureq::{Error, Timeout};
    match e {
        Error::Timeout(Timeout::Global) => Failed::Final(total_deadline()),
        Error::Timeout(which) => Failed::Retry(FetchFailure::Timeout(match which {
            Timeout::PerRead => "no data within the per-read timeout",
            Timeout::PerWrite => "no write progress within the per-write timeout",
            Timeout::SendRequest => "sending the request",
            Timeout::RecvResponse => "waiting for the reply headers",
            Timeout::Resolve => "resolving the host name",
            Timeout::Connect => "connecting",
            _ => "waiting for the reply",
        })),
        // rustls reports a failed handshake as an I/O error that wraps its own (`InvalidData`).
        Error::Io(e) => match e
            .get_ref()
            .and_then(|inner| inner.downcast_ref::<rustls::Error>())
        {
            Some(tls) => Failed::Final(FetchFailure::Tls(tls_phrase(tls))),
            None => Failed::Retry(FetchFailure::Network(e.kind().to_string())),
        },
        Error::HostNotFound => Failed::Retry(FetchFailure::Network("host not found".into())),
        Error::ConnectionFailed => Failed::Retry(FetchFailure::Network("connection failed".into())),
        Error::Protocol(_) => Failed::Retry(FetchFailure::Network("malformed HTTP reply".into())),
        Error::ConnectProxyFailed(why) => classify_proxy(&why),
        Error::Rustls(e) => Failed::Final(FetchFailure::Tls(tls_phrase(&e))),
        Error::Tls(_) => Failed::Final(FetchFailure::Tls("TLS handshake failed")),
        _ => Failed::Final(FetchFailure::Network("HTTP client error".into())),
    }
}

/// A refused CONNECT. Retried: no reply, and a 5xx or 429 reply; final: every other reply — a 407 (wrong password) or
/// 403 above all, as retrying a wrong password can lock a corporate account.
// Reads ureq 3.6.0's own wording (`unversioned/transport/connect.rs`): exactly "proxy server did not respond", and
//   "proxy server responded " + three ASCII digits + "/" + the reason. Only the digits are taken from the proxy's reply.
//   If a ureq bump rewords either, the match fails and the refusal becomes final — fewer retries, never a retried wrong
//   password.
fn classify_proxy(why: &str) -> Failed {
    if why == "proxy server did not respond" {
        return Failed::Retry(FetchFailure::Network("the proxy did not respond".into()));
    }
    let status = why
        .strip_prefix("proxy server responded ")
        .and_then(|rest| rest.as_bytes().get(..4))
        .filter(|head| head[..3].iter().all(u8::is_ascii_digit) && head[3] == b'/')
        .and_then(|head| std::str::from_utf8(&head[..3]).ok())
        .and_then(|code| code.parse::<u16>().ok());
    match status {
        Some(code @ (429 | 500..=599)) => Failed::Retry(FetchFailure::Network(format!(
            "the proxy refused the tunnel (HTTP {code})"
        ))),
        Some(code) => Failed::Final(FetchFailure::Network(format!(
            "the proxy refused the tunnel (HTTP {code})"
        ))),
        None => Failed::Final(FetchFailure::Network("the proxy refused the tunnel".into())),
    }
}

/// A rustls error as a fixed phrase: its own text can quote the names in the server's certificate.
fn tls_phrase(e: &rustls::Error) -> &'static str {
    use rustls::CertificateError as C;
    match e {
        rustls::Error::InvalidCertificate(cert) => match cert {
            C::UnknownIssuer | C::BadSignature | C::BadEncoding | C::Revoked => {
                "certificate not trusted"
            }
            C::NotValidForName | C::NotValidForNameContext { .. } => "certificate name mismatch",
            C::Expired
            | C::ExpiredContext { .. }
            | C::NotValidYet
            | C::NotValidYetContext { .. } => "certificate expired or not yet valid",
            _ => "certificate refused",
        },
        _ => "TLS handshake failed",
    }
}

enum Hasher {
    Sha256(Sha256),
    Sha512(Sha512),
}

impl Hasher {
    fn new(integrity: &Integrity) -> Hasher {
        match integrity {
            Integrity::Sha256(_) => Hasher::Sha256(Sha256::new()),
            Integrity::Sha512(_) => Hasher::Sha512(Sha512::new()),
        }
    }

    fn update(&mut self, bytes: &[u8]) {
        match self {
            Hasher::Sha256(h) => h.update(bytes),
            Hasher::Sha512(h) => h.update(bytes),
        }
    }

    fn matches(self, integrity: &Integrity) -> bool {
        match (self, integrity) {
            (Hasher::Sha256(h), Integrity::Sha256(want)) => h.finalize().as_slice() == want,
            (Hasher::Sha512(h), Integrity::Sha512(want)) => h.finalize().as_slice() == want,
            _ => false,
        }
    }
}

/// `<dest>.part`, removed on drop unless it was renamed to the destination.
struct PartFile {
    path: PathBuf,
    landed: bool,
}

impl PartFile {
    fn new(dest: &Path) -> Result<PartFile, Failed> {
        let Some(name) = dest.file_name() else {
            return Err(Failed::Final(FetchFailure::Local(
                "the destination has no file name".into(),
            )));
        };
        let mut part_name = name.to_os_string();
        part_name.push(".part");
        Ok(PartFile {
            path: dest.with_file_name(part_name),
            landed: false,
        })
    }

    fn create(&self) -> Result<File, Failed> {
        // A `.part` a process that died mid-download left behind.
        match std::fs::remove_file(&self.path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(local(e)),
            _ => {}
        }
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&self.path)
            .map_err(local)
    }

    /// Renames the finished file to `dest`, which must not exist yet.
    fn land(mut self, dest: &Path) -> Result<(), Failed> {
        rename_no_replace(&self.path, dest).map_err(local)?;
        self.landed = true;
        Ok(())
    }
}

impl Drop for PartFile {
    fn drop(&mut self) {
        if self.landed {
            return;
        }
        if let Err(e) = std::fs::remove_file(&self.path) {
            if e.kind() != io::ErrorKind::NotFound {
                tracing::warn!(path = %self.path.display(), "runtime download temp file not removed: {e}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_production_client_trusts_the_os_store_takes_https_only_and_brings_its_own_ring_provider()
    {
        let config = production_config(&ProxySettings::default()).expect("production config");
        assert!(config.https_only());
        assert_eq!(config.max_redirects(), 0, "redirects are ours to follow");
        assert!(!config.http_status_as_error());
        assert!(
            config.proxy().is_none(),
            "no proxy read from the environment"
        );
        let tls = config.tls_config();
        assert_eq!(tls.provider(), TlsProvider::Rustls);
        assert!(
            matches!(tls.root_certs(), RootCerts::PlatformVerifier),
            "{:?}",
            tls.root_certs()
        );
        let provider = tls
            .unversioned_rustls_crypto_provider()
            .as_ref()
            .expect("a provider handed to this client");
        // rustls' ring provider's random source is its private `Ring` type; aws-lc-rs' is `AwsLcRs`.
        assert_eq!(format!("{:?}", provider.secure_random), "Ring");
        assert!(
            rustls::crypto::CryptoProvider::get_default().is_none(),
            "no process-wide default provider"
        );
        let timeouts = config.timeouts();
        assert_eq!(timeouts.resolve, Some(Duration::from_secs(10)));
        assert_eq!(timeouts.connect, Some(Duration::from_secs(30)));
        assert_eq!(timeouts.send_request, Some(Duration::from_secs(30)));
        assert_eq!(timeouts.recv_response, Some(Duration::from_secs(30)));
        assert_eq!(config.timeout_per_read(), Some(Duration::from_secs(30)));
    }

    #[test]
    fn the_default_limits_are_the_planned_production_values() {
        let limits = FetchLimits::default();
        assert_eq!(limits.total, Duration::from_secs(15 * 60));
        assert_eq!(limits.retries, 3);
        assert_eq!(limits.backoff, Duration::from_secs(1));
        assert_eq!(
            (limits.max_tarballs, limits.max_tarball_bytes),
            (MAX_TARBALLS, MAX_TARBALL_BYTES)
        );
    }

    #[test]
    fn the_proxy_settings_take_the_file_first_then_the_environment() {
        let env = ProxySettings::from_lookup(|name| match name {
            "HTTPS_PROXY" => Some("http://env-upper:1".into()),
            "https_proxy" => Some("  ".into()),
            "all_proxy" => Some("http://env-all:1".into()),
            "NO_PROXY" => Some("env.example".into()),
            _ => None,
        });
        assert_eq!(
            env.https_proxy.as_deref(),
            Some("http://env-upper:1"),
            "an empty value counts as unset"
        );
        assert_eq!(env.no_proxy.as_deref(), Some("env.example"));
        let only_all =
            ProxySettings::from_lookup(|name| (name == "ALL_PROXY").then(|| "http://all:1".into()));
        assert_eq!(only_all.https_proxy.as_deref(), Some("http://all:1"));

        let file = ProxySettings {
            https_proxy: Some("http://file:2".into()),
            no_proxy: None,
        };
        let effective = ProxySettings::effective(&file, &env);
        assert_eq!(effective.https_proxy.as_deref(), Some("http://file:2"));
        assert_eq!(
            effective.no_proxy.as_deref(),
            Some("env.example"),
            "a value the file lacks comes from the environment"
        );
    }

    #[test]
    fn a_proxy_keeps_its_credentials_and_no_proxy_list() {
        let proxy = build_proxy(&ProxySettings {
            https_proxy: Some("http://user:p%40ss@proxy.example:3128".into()),
            no_proxy: Some(" .internal.example , registry.example ,".into()),
        })
        .expect("a valid proxy")
        .expect("a proxy");
        assert_eq!((proxy.host(), proxy.port()), ("proxy.example", 3128));
        assert_eq!(
            (proxy.username(), proxy.password()),
            (Some("user"), Some("p@ss"))
        );
        let uri = |s: &str| s.parse::<ureq::http::Uri>().expect("uri");
        assert!(proxy.is_no_proxy(&uri("https://registry.example/x.tgz")));
        assert!(proxy.is_no_proxy(&uri("https://a.internal.example/x.tgz")));
        assert!(!proxy.is_no_proxy(&uri("https://registry.npmjs.org/x.tgz")));
    }

    #[test]
    fn a_proxy_that_is_not_an_http_proxy_url_fails_without_repeating_it() {
        for raw in ["socks5://user:secret@h:1080", "http://user:secret@[::1"] {
            let e = build_proxy(&ProxySettings {
                https_proxy: Some(raw.into()),
                no_proxy: None,
            })
            .expect_err(raw);
            assert!(matches!(e.failure(), FetchFailure::Proxy(_)), "{raw}: {e}");
            assert!(!e.to_string().contains("secret"), "{e}");
        }
        assert!(build_proxy(&ProxySettings::default())
            .expect("no proxy")
            .is_none());
    }

    fn host_lock(base_url: &str, file: &str) -> HostLock {
        HostLock {
            version: "24.23.0".into(),
            base_url: Url::parse(base_url).expect("base url"),
            artifacts: Default::default(),
        }
        .with_artifact(file)
    }

    impl HostLock {
        fn with_artifact(mut self, file: &str) -> HostLock {
            self.artifacts.insert(
                "win-x64".into(),
                NodeArtifact {
                    file: file.into(),
                    sha256: [0; 32],
                    node: "node.exe".into(),
                    npm_cli: "npm-cli.js".into(),
                },
            );
            self
        }
    }

    #[test]
    fn a_node_url_is_the_base_plus_pushed_segments() {
        let lock = host_lock("https://nodejs.org/dist/", "node-v24.23.0-win-x64.zip");
        let target = FetchTarget::node_archive(&lock, &lock.artifacts["win-x64"]).expect("target");
        assert_eq!(
            target.url().as_str(),
            "https://nodejs.org/dist/v24.23.0/node-v24.23.0-win-x64.zip"
        );
        assert_eq!(
            target.origin,
            Url::parse("https://nodejs.org/").unwrap().origin()
        );

        // The lock parser refuses such a name; built by hand, it still stays one escaped segment.
        let lock = host_lock("https://nodejs.org/dist/", "../x?y#z");
        let target = FetchTarget::node_archive(&lock, &lock.artifacts["win-x64"]).expect("target");
        assert_eq!(target.url().query(), None);
        assert_eq!(target.url().fragment(), None);
        assert_eq!(
            target.url().path_segments().map(|s| s.count()),
            Some(3),
            "{}",
            target.url()
        );
        assert!(
            target.url().path().starts_with("/dist/v24.23.0/"),
            "{}",
            target.url()
        );
    }

    #[test]
    fn a_target_is_named_by_its_origin_and_lock_label() {
        let lock = host_lock("https://nodejs.org:8443/dist/", "node-v24.23.0-win-x64.zip");
        let target = FetchTarget::node_archive(&lock, &lock.artifacts["win-x64"]).expect("target");
        assert_eq!(target.label(), "node-v24.23.0-win-x64.zip");
        let e = FetchError::new(&target, FetchFailure::Status(404));
        assert_eq!(e.origin(), Some("https://nodejs.org:8443"));
        assert_eq!(
            e.to_string(),
            "node-v24.23.0-win-x64.zip from https://nodejs.org:8443: HTTP status 404"
        );
    }

    #[test]
    fn a_label_keeps_a_plain_charset_and_a_length_cap() {
        assert_eq!(
            shown_label("node_modules/@scope/pkg@1.0.0+b.1"),
            "node_modules/@scope/pkg@1.0.0+b.1"
        );
        for bad in ["", "a b", "x:y", "caf\u{e9}", "a\nb", "tok=en"] {
            assert_eq!(shown_label(bad), "(not shown)", "{bad:?}");
        }
        let long = "a".repeat(200);
        let cut = shown_label(&long);
        assert_eq!(cut.chars().count(), MAX_LABEL);
        assert!(cut.ends_with('…'));
        assert_eq!(shown_label(&"a".repeat(MAX_LABEL)), "a".repeat(MAX_LABEL));
    }

    #[test]
    fn debug_shows_no_url_path_or_proxy_list() {
        let lock = host_lock(
            "https://mirror.example/SECRET-TOKEN/dist/",
            "node-v24.23.0-win-x64.zip",
        );
        let target = FetchTarget::node_archive(&lock, &lock.artifacts["win-x64"]).expect("target");
        let text = format!("{target:?}");
        assert!(!text.contains("SECRET-TOKEN"), "{text}");
        assert!(
            text.contains("https://mirror.example") && text.contains("node-v24.23.0-win-x64.zip"),
            "{text}"
        );
        let fetcher = HttpFetcher::for_tests(
            &ProxySettings {
                https_proxy: Some("http://user:hunter2@proxy.example:3128".into()),
                no_proxy: Some("secret.internal".into()),
            },
            FetchLimits::default(),
            None,
        )
        .expect("fetcher");
        let text = format!("{fetcher:?}");
        assert!(
            !text.contains("hunter2") && !text.contains("proxy.example"),
            "{text}"
        );
        let text = format!(
            "{:?}",
            ProxySettings {
                https_proxy: None,
                no_proxy: Some("secret.internal, other".into()),
            }
        );
        assert!(
            !text.contains("secret.internal") && text.contains("Some(2)"),
            "{text}"
        );
    }

    #[test]
    fn a_proxy_refusal_is_retried_only_without_a_reply_or_on_5xx_and_429() {
        let retried = |why: &str| matches!(classify_proxy(why), Failed::Retry(_));
        assert!(retried("proxy server did not respond"));
        assert!(retried("proxy server responded 503/Service Unavailable"));
        assert!(retried("proxy server responded 429/Too Many Requests"));
        for final_ in [
            "proxy server responded 407/Proxy Authentication Required",
            "proxy server responded 403/Forbidden",
            "proxy server responded 400/Bad Request",
            "a reworded message",
            "proxy server did not respond in time",
            "Proxy server did not respond",
            "proxy server responded 503",
            "proxy server responded 50/x",
            "proxy server responded 5030/x",
            "proxy server responded +03/x",
            "proxy server responded 503 /x",
        ] {
            assert!(!retried(final_), "{final_}");
        }
    }

    #[test]
    fn a_tls_error_becomes_a_fixed_phrase() {
        use rustls::CertificateError as C;
        let cert = rustls::Error::InvalidCertificate;
        assert_eq!(
            tls_phrase(&cert(C::UnknownIssuer)),
            "certificate not trusted"
        );
        assert_eq!(
            tls_phrase(&cert(C::NotValidForName)),
            "certificate name mismatch"
        );
        assert_eq!(
            tls_phrase(&cert(C::Expired)),
            "certificate expired or not yet valid"
        );
        assert_eq!(
            tls_phrase(&rustls::Error::General("CN=secret.internal".into())),
            "TLS handshake failed"
        );
    }

    #[test]
    fn proxy_settings_debug_hides_the_credentials() {
        let settings = ProxySettings {
            https_proxy: Some("http://user:hunter2@proxy.example:3128".into()),
            no_proxy: Some("example.org".into()),
        };
        let text = format!("{settings:?}");
        assert!(
            !text.contains("hunter2") && !text.contains("user"),
            "{text}"
        );
        assert!(text.contains("proxy.example:3128"), "{text}");
        let unparsed = ProxySettings {
            https_proxy: Some("user:hunter2@proxy".into()),
            no_proxy: None,
        };
        assert!(!format!("{unparsed:?}").contains("hunter2"));
    }
}
