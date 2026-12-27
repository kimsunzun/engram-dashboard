//! The phone's one link-adapter endpoint: made at start, made anew when the key or a method changes, and shared by every dial ([`PhoneDialer`]).
//! - It only dials: it offers no protocol, refuses every key, and does not announce itself on the same network — a phone is no PC to add.
//! - ★A dial waits for the front★, so nothing knocks from the background: the transport's retries end in its own time limit there, without a packet.
//! - A dial also waits while the endpoint is being made, so one asked right after a change goes out on the new endpoint.
// ADR-0388 · ADR-0552 · ADR-0554

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use engram_dashboard_base::sync;
use engram_dashboard_protocol::{PHONE_LINK_MAX_MESSAGE_BYTES, PHONE_LINK_PROTOCOL};
use engram_dashboard_transport::iroh::{
    Helper, IrohAcceptPolicy, IrohConfig, IrohEndpoint, IrohListener, IrohProtocol, LanConfig,
};
use engram_dashboard_transport::{
    Address, Clock, DialFailure, Dialer, LinkError, LinkRefusal, LinkRx, LinkTx,
};
use futures_util::future::BoxFuture;
use tokio::sync::watch;

use super::store::{Key, Methods};

/// The mDNS service of Engram's PCs (the daemon's `LAN_SERVICE`), which the phone looks them up in.
// ADR-0465
const LAN_SERVICE: &str = "engram-peer";

/// Held while a search on the same network runs: Android drops multicast packets without it, and holding it costs battery.
pub(super) trait MulticastLock: Send + Sync {
    /// Must not block; the calls take effect in the order they are made.
    fn hold(&self, on: bool);
}

/// What the endpoint is made from; `Err` = there is no key, so none is made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Want {
    pub(super) key: Result<Key, String>,
    pub(super) methods: Methods,
    /// 127.0.0.1 only — for tests.
    pub(super) loopback_only: bool,
}

#[derive(Clone)]
enum State {
    Starting,
    Up(Arc<Up>),
    Failed(String),
}

struct Up {
    endpoint: IrohEndpoint,
    lan: bool,
    /// Dropped only with the endpoint (its own rule).
    _listener: IrohListener,
}

struct Slot {
    want: Want,
    /// Goes up with each `want`, so an endpoint made for an older one is not put up.
    number: u64,
    state: State,
}

/// How the endpoint is doing, for the page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum EndpointView {
    Starting,
    Up,
    Failed(String),
}

pub(super) struct PhoneEndpoint {
    slot: watch::Sender<Slot>,
}

impl PhoneEndpoint {
    pub(super) fn new(want: Want) -> Arc<Self> {
        Arc::new(Self {
            slot: watch::Sender::new(Slot {
                want,
                number: 0,
                state: State::Starting,
            }),
        })
    }

    pub(super) fn view(&self) -> EndpointView {
        match &self.slot.borrow().state {
            State::Starting => EndpointView::Starting,
            State::Up(_) => EndpointView::Up,
            State::Failed(why) => EndpointView::Failed(why.clone()),
        }
    }

    /// Makes the endpoint anew from `want` when that differs from what it is made from, or when the last try failed. Live links on the old one end.
    pub(super) fn apply(&self, want: Want) {
        self.slot.send_if_modified(|slot| {
            if slot.want == want && !matches!(slot.state, State::Failed(_)) {
                return false;
            }
            slot.want = want;
            slot.number += 1;
            slot.state = State::Starting;
            true
        });
    }

    /// Tells the adapter to look at the phone's networks again, which it cannot see itself on Android; a failed endpoint is tried once more.
    pub(super) async fn network_changed(&self) {
        let (state, want) = {
            let slot = self.slot.borrow();
            (slot.state.clone(), slot.want.clone())
        };
        match state {
            State::Up(up) => up.endpoint.network_change().await,
            State::Failed(_) => self.apply(want),
            State::Starting => {}
        }
    }

    /// Keeps the endpoint as wanted; ends with the runtime. `changed` runs after each step.
    pub(super) async fn run(self: Arc<Self>, clock: Arc<dyn Clock>, changed: impl Fn() + Send) {
        let mut wanted = self.slot.subscribe();
        let mut up: Option<Arc<Up>> = None;
        let mut made = None;
        loop {
            let (number, want) = {
                let slot = wanted.borrow_and_update();
                (slot.number, slot.want.clone())
            };
            if made != Some(number) {
                made = Some(number);
                changed();
                if let Some(old) = up.take() {
                    old.endpoint.close().await;
                }
                let state = match make(want, clock.clone()).await {
                    Ok(new) => {
                        let new = Arc::new(new);
                        up = Some(new.clone());
                        State::Up(new)
                    }
                    Err(why) => {
                        tracing::error!(module = "phone_link", "endpoint not up: {why}");
                        State::Failed(why)
                    }
                };
                self.slot.send_if_modified(|slot| {
                    let current = slot.number == number;
                    if current {
                        slot.state = state;
                    }
                    current
                });
                changed();
            }
            if wanted.changed().await.is_err() {
                return;
            }
        }
    }

    async fn ready(&self) -> Result<Arc<Up>, LinkError> {
        let mut slot = self.slot.subscribe();
        let ready = slot
            .wait_for(|slot| !matches!(slot.state, State::Starting))
            .await
            .map(|slot| slot.state.clone());
        match ready {
            Ok(State::Up(up)) => Ok(up),
            Ok(State::Failed(why)) => Err(LinkError::new(format!("no endpoint: {why}"))),
            Ok(State::Starting) | Err(_) => Err(LinkError::new("no endpoint")),
        }
    }
}

async fn make(want: Want, clock: Arc<dyn Clock>) -> Result<Up, String> {
    let Want {
        key,
        methods,
        loopback_only,
    } = want;
    let lan = methods.lan && !loopback_only;
    let config = IrohConfig {
        secret_key: *key?.expose(),
        protocols: Vec::new(),
        listen_port: 0,
        loopback_only,
        relay: match (methods.relay_on, methods.relay) {
            (false, _) => Helper::Disabled,
            (true, None) => Helper::Default,
            (true, Some(url)) => Helper::Url(url),
        },
        address_lookup: Helper::Disabled,
        lan: lan.then(|| LanConfig {
            service_name: LAN_SERVICE.to_owned(),
            name: String::new(),
            announce: false,
        }),
    };
    // Nothing gets this far on an endpoint that offers no protocol.
    let accept = IrohAcceptPolicy {
        accept_if: Arc::new(|_: &[u8; 32], _: &[u8]| Err(LinkRefusal::NotAccepted)),
        handshake_timeout: Duration::from_secs(10),
        stream_accept_timeout: Duration::from_secs(10),
        max_pending: 0,
    };
    let (endpoint, listener) = IrohEndpoint::bind(config, accept, clock)
        .await
        .map_err(|e| e.message)?;
    Ok(Up {
        endpoint,
        lan,
        _listener: listener,
    })
}

/// How many dials in a row did not reach the PC. A dial that was given up from outside before its answer counts too: the time limit ends one that way.
#[derive(Default)]
pub(super) struct FailedTries(AtomicU32);

impl FailedTries {
    pub(super) fn now(&self) -> u32 {
        self.0.load(Ordering::SeqCst)
    }

    pub(super) fn reset(&self) {
        self.0.store(0, Ordering::SeqCst);
    }
}

pub(super) struct PhoneDialer {
    pub(super) endpoint: Arc<PhoneEndpoint>,
    pub(super) in_front: watch::Receiver<bool>,
    pub(super) multicast: Arc<Searches>,
    pub(super) tries: Arc<FailedTries>,
    /// Runs when [`Self::tries`] changed.
    pub(super) changed: Arc<dyn Fn() + Send + Sync>,
}

impl Dialer for PhoneDialer {
    fn dial(
        &self,
        addr: &Address,
    ) -> BoxFuture<'_, Result<(Box<dyn LinkTx>, Box<dyn LinkRx>), DialFailure>> {
        let addr = addr.clone();
        Box::pin(async move {
            let mut in_front = self.in_front.clone();
            if in_front.wait_for(|front| *front).await.is_err() {
                return Err(LinkError::new("the app is ending").into());
            }
            let mut attempt = Attempt {
                dialer: self,
                reached: false,
            };
            let up = self.endpoint.ready().await?;
            let _search = up.lan.then(|| self.multicast.clone().begin());
            let dialed = up
                .endpoint
                .dialer(IrohProtocol {
                    alpn: PHONE_LINK_PROTOCOL.to_vec(),
                    max_payload: PHONE_LINK_MAX_MESSAGE_BYTES,
                })
                .dial(&addr)
                .await;
            attempt.reached = !matches!(dialed, Err(DialFailure::Unreachable(_)));
            dialed
        })
    }
}

/// Counts itself when it goes.
struct Attempt<'a> {
    dialer: &'a PhoneDialer,
    /// The PC answered, a refusal included.
    reached: bool,
}

impl Drop for Attempt<'_> {
    fn drop(&mut self) {
        let tries = &self.dialer.tries.0;
        let changed = if self.reached {
            tries.swap(0, Ordering::SeqCst) != 0
        } else {
            tries.fetch_add(1, Ordering::SeqCst);
            true
        };
        if changed {
            (self.dialer.changed)();
        }
    }
}

/// The running searches on the same network; the multicast lock is held while there is one.
pub(super) struct Searches {
    lock: Arc<dyn MulticastLock>,
    running: Mutex<usize>,
}

impl Searches {
    pub(super) fn new(lock: Arc<dyn MulticastLock>) -> Arc<Self> {
        Arc::new(Self {
            lock,
            running: Mutex::new(0),
        })
    }

    fn begin(self: Arc<Self>) -> Search {
        let mut running = sync::lock(&self.running);
        *running += 1;
        if *running == 1 {
            self.lock.hold(true);
        }
        drop(running);
        Search(self)
    }
}

struct Search(Arc<Searches>);

impl Drop for Search {
    fn drop(&mut self) {
        let mut running = sync::lock(&self.0.running);
        *running -= 1;
        if *running == 0 {
            self.0.lock.hold(false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Recorded(Mutex<Vec<bool>>);

    impl MulticastLock for Recorded {
        fn hold(&self, on: bool) {
            self.0.lock().unwrap().push(on);
        }
    }

    #[test]
    fn the_multicast_lock_is_held_from_the_first_search_to_the_end_of_the_last() {
        let lock = Arc::new(Recorded::default());
        let searches = Searches::new(lock.clone());
        let first = searches.clone().begin();
        let second = searches.clone().begin();
        drop(first);
        assert_eq!(*lock.0.lock().unwrap(), [true], "one still runs");
        drop(second);
        assert_eq!(*lock.0.lock().unwrap(), [true, false]);
        drop(searches.begin());
        assert_eq!(*lock.0.lock().unwrap(), [true, false, true, false]);
    }
}
