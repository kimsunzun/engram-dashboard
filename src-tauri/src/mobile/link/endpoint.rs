//! The phone's one link-adapter endpoint: made at start, made anew when the key or a method changes, and shared by every dial ([`PhoneDialer`]).
//! - It only dials: it offers no protocol, refuses every key, and does not announce itself on the same network — a phone is no PC to add.
//! - ★A dial waits for the front★, and looks again after everything else it waits for, so nothing knocks from the background: the transport's retries end in its own time limit there, without
//!   a packet.
//! - On the same network a dial begins only when Android lets multicast through ([`Searches`]), or its first question would have no answer. The adapter asks there only while it looks a PC up.
//! - A dial also waits while the endpoint is being made, so one asked right after a change goes out on the new endpoint.
// ADR-0388 · ADR-0552 · ADR-0554

use std::sync::{Arc, Mutex};
use std::time::Duration;

use engram_dashboard_base::sync;
use engram_dashboard_protocol::{LAN_SERVICE, PHONE_LINK_MAX_MESSAGE_BYTES, PHONE_LINK_PROTOCOL};
use engram_dashboard_transport::iroh::{
    Helper, IrohAcceptPolicy, IrohConfig, IrohEndpoint, IrohListener, IrohProtocol, LanConfig,
};
use engram_dashboard_transport::{
    Address, Clock, DialFailure, Dialer, LinkError, LinkRefusal, LinkRx, LinkTx,
};
use futures_util::future::{BoxFuture, FutureExt, Shared};
use tokio::sync::watch;

use super::store::{Key, Methods};

/// Held while a search on the same network runs: Android drops multicast packets without it, and holding it costs battery.
pub(super) trait MulticastLock: Send + Sync {
    /// The call itself asks, and must not block; the calls take effect in the order they are made. The answer comes when Android did it, or could not.
    fn hold(&self, on: bool) -> BoxFuture<'static, ()>;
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
    /// `search_error` = why the last search on the same network did not start.
    Up {
        search_error: Option<String>,
    },
    Failed(String),
}

impl Slot {
    fn make_anew(&mut self) {
        self.number += 1;
        self.state = State::Starting;
    }
}

pub(super) struct PhoneEndpoint {
    slot: watch::Sender<Slot>,
    /// Runs once, between [`Self::network_changed`]'s look at the state and what it does about it.
    #[cfg(test)]
    between: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl PhoneEndpoint {
    pub(super) fn new(want: Want) -> Arc<Self> {
        Arc::new(Self {
            slot: watch::Sender::new(Slot {
                want,
                number: 0,
                state: State::Starting,
            }),
            #[cfg(test)]
            between: Mutex::default(),
        })
    }

    /// How the endpoint made from `want` is doing: one made from something older is none of it.
    pub(super) fn view(&self, want: &Want) -> EndpointView {
        let slot = self.slot.borrow();
        match &slot.state {
            _ if slot.want != *want => EndpointView::Starting,
            State::Starting => EndpointView::Starting,
            State::Up(up) => EndpointView::Up {
                search_error: up.endpoint.lan_error().borrow().clone(),
            },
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
            slot.make_anew();
            true
        });
    }

    /// Tells the adapter to look at the phone's networks again, which it cannot see itself on Android; a failed endpoint is tried once more.
    pub(super) async fn network_changed(&self) {
        let state = self.slot.borrow().state.clone();
        if let State::Up(up) = state {
            up.endpoint.network_change().await;
            return;
        }
        #[cfg(test)]
        if let Some(run) = sync::lock(&self.between).take() {
            run();
        }
        self.retry_failed();
    }

    /// Makes a failed endpoint once more; one that is up or being made is left alone. A dial that begins after this waits for the new one.
    pub(super) fn retry_failed(&self) {
        // On what is wanted at this moment, never on a copy from an earlier look: a key or a method may have changed since.
        self.slot.send_if_modified(|slot| {
            let failed = matches!(slot.state, State::Failed(_));
            if failed {
                slot.make_anew();
            }
            failed
        });
    }

    /// As if the endpoint could not be made; the next try can.
    #[cfg(test)]
    pub(super) fn pretend_failed(&self) {
        self.slot
            .send_modify(|slot| slot.state = State::Failed("no socket".into()));
    }

    #[cfg(test)]
    pub(super) fn pretend_search_error(&self, why: Option<&str>) {
        let State::Up(up) = self.slot.borrow().state.clone() else {
            panic!("no endpoint is up");
        };
        up.endpoint.pretend_lan_error(why);
    }

    /// Keeps the endpoint as wanted; ends with the runtime. `changed` runs after each step, and when a search on the same network fails to start or starts again.
    pub(super) async fn run(self: Arc<Self>, clock: Arc<dyn Clock>, changed: impl Fn() + Send) {
        let mut wanted = self.slot.subscribe();
        let mut up: Option<Arc<Up>> = None;
        let mut search_error: Option<watch::Receiver<Option<String>>> = None;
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
                        search_error = Some(new.endpoint.lan_error());
                        up = Some(new.clone());
                        State::Up(new)
                    }
                    Err(why) => {
                        search_error = None;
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
            tokio::select! {
                wanted = wanted.changed() => if wanted.is_err() {
                    return;
                },
                () = next_search_error(&mut search_error) => changed(),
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

/// Comes back when the search on the same network fails to start, for another reason than before, or starts again. Never without an endpoint.
async fn next_search_error(search_error: &mut Option<watch::Receiver<Option<String>>>) {
    if let Some(error) = search_error {
        if error.changed().await.is_ok() {
            if let Some(why) = &*error.borrow_and_update() {
                tracing::warn!(
                    module = "phone_link",
                    "Local network search not started: {why}"
                );
            }
            return;
        }
    }
    std::future::pending().await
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

/// How many dials in a row did not reach the PC, for the address dialed last. A dial that was given up from outside before its answer counts too: the time limit ends one that way. ★A dial of
/// another address counts for nobody★: one of the PC before can end long after it was left.
#[derive(Default)]
pub(super) struct FailedTries(Mutex<Option<(Address, u32)>>);

impl FailedTries {
    pub(super) fn of(&self, addr: &Address) -> u32 {
        match &*sync::lock(&self.0) {
            Some((dialed, count)) if dialed == addr => *count,
            _ => 0,
        }
    }

    pub(super) fn reset(&self) {
        *sync::lock(&self.0) = None;
    }

    fn begin(&self, addr: &Address) {
        let mut now = sync::lock(&self.0);
        if !now.as_ref().is_some_and(|(dialed, _)| dialed == addr) {
            *now = Some((addr.clone(), 0));
        }
    }

    /// Whether the count changed.
    fn end(&self, addr: &Address, reached: bool) -> bool {
        match &mut *sync::lock(&self.0) {
            Some((dialed, count)) if dialed == addr => {
                let before = std::mem::replace(count, if reached { 0 } else { *count + 1 });
                *count != before
            }
            _ => false,
        }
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
            let (mut attempt, up, _search) = loop {
                if in_front.wait_for(|front| *front).await.is_err() {
                    return Err(LinkError::new("the app is ending").into());
                }
                let mut attempt = Attempt::begin(self, &addr);
                let up = self.endpoint.ready().await?;
                let search = match up.lan {
                    true => Some(self.multicast.clone().begin().await),
                    false => None,
                };
                // The app may have left meanwhile.
                // ADR-0554
                if *in_front.borrow() {
                    break (attempt, up, search);
                }
                attempt.end = End::NotMade;
            };
            let dialed = up
                .endpoint
                .dialer(IrohProtocol {
                    alpn: PHONE_LINK_PROTOCOL.to_vec(),
                    max_payload: PHONE_LINK_MAX_MESSAGE_BYTES,
                })
                .dial(&addr)
                .await;
            if !matches!(dialed, Err(DialFailure::Unreachable(_))) {
                attempt.end = End::Reached;
            }
            dialed
        })
    }
}

/// Counts itself when it goes.
struct Attempt<'a> {
    dialer: &'a PhoneDialer,
    addr: Address,
    end: End,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum End {
    Unreached,
    /// The PC answered, a refusal included.
    Reached,
    /// Nothing was dialed.
    NotMade,
}

impl<'a> Attempt<'a> {
    fn begin(dialer: &'a PhoneDialer, addr: &Address) -> Self {
        dialer.tries.begin(addr);
        Self {
            dialer,
            addr: addr.clone(),
            end: End::Unreached,
        }
    }
}

impl Drop for Attempt<'_> {
    fn drop(&mut self) {
        if self.end == End::NotMade {
            return;
        }
        if self.dialer.tries.end(&self.addr, self.end == End::Reached) {
            (self.dialer.changed)();
        }
    }
}

/// The running searches on the same network; the multicast lock is held while there is one.
pub(super) struct Searches {
    lock: Arc<dyn MulticastLock>,
    running: Mutex<Running>,
}

#[derive(Default)]
struct Running {
    count: usize,
    /// Android's answer to the first of them, for every one that begins while it is still out.
    granted: Option<Shared<BoxFuture<'static, ()>>>,
}

impl Searches {
    pub(super) fn new(lock: Arc<dyn MulticastLock>) -> Arc<Self> {
        Arc::new(Self {
            lock,
            running: Mutex::default(),
        })
    }

    /// Comes back when multicast comes through. A search given up before that is over too.
    async fn begin(self: Arc<Self>) -> Search {
        let (search, granted) = {
            let mut running = sync::lock(&self.running);
            running.count += 1;
            if running.count == 1 {
                running.granted = Some(self.lock.hold(true).shared());
            }
            (Search(self.clone()), running.granted.clone())
        };
        if let Some(granted) = granted {
            granted.await;
        }
        search
    }
}

struct Search(Arc<Searches>);

impl Drop for Search {
    fn drop(&mut self) {
        let mut running = sync::lock(&self.0.running);
        running.count -= 1;
        if running.count == 0 {
            running.granted = None;
            // Nobody waits for the release.
            drop(self.0.lock.hold(false));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use engram_dashboard_transport::iroh::{dial_address, public_key};
    use engram_dashboard_transport::SystemClock;
    use futures_util::future::poll_immediate;
    use tokio::sync::oneshot;

    /// Android as the test plays it: a hold is answered when the test says so.
    #[derive(Default)]
    struct Android {
        calls: Mutex<Vec<bool>>,
        asked: Mutex<Vec<oneshot::Sender<()>>>,
    }

    impl Android {
        fn calls(&self) -> Vec<bool> {
            self.calls.lock().unwrap().clone()
        }

        fn grant(&self) {
            for asked in self.asked.lock().unwrap().drain(..) {
                let _ = asked.send(());
            }
        }
    }

    impl MulticastLock for Android {
        fn hold(&self, on: bool) -> BoxFuture<'static, ()> {
            self.calls.lock().unwrap().push(on);
            let (done, answer) = oneshot::channel();
            self.asked.lock().unwrap().push(done);
            Box::pin(async move {
                let _ = answer.await;
            })
        }
    }

    #[tokio::test]
    async fn the_multicast_lock_is_held_from_the_first_search_to_the_end_of_the_last() {
        let android = Arc::new(Android::default());
        let searches = Searches::new(android.clone());
        let mut first = Box::pin(searches.clone().begin());
        let mut second = Box::pin(searches.clone().begin());
        assert!(poll_immediate(&mut first).await.is_none());
        assert!(
            poll_immediate(&mut second).await.is_none(),
            "the lock is not there for the second either"
        );
        android.grant();
        let (first, second) = (first.await, second.await);
        drop(first);
        assert_eq!(android.calls(), [true], "one still runs");
        drop(second);
        assert_eq!(android.calls(), [true, false]);

        // Given up while Android has not answered.
        let mut third = Box::pin(searches.begin());
        assert!(poll_immediate(&mut third).await.is_none());
        drop(third);
        assert_eq!(android.calls(), [true, false, true, false]);
    }

    fn wanted(key: u8) -> Want {
        Want {
            key: Ok(Key::of([key; 32])),
            methods: Methods::default(),
            loopback_only: true,
        }
    }

    async fn until(what: &str, mut done: impl FnMut() -> bool) {
        let deadline = std::time::Instant::now() + Duration::from_secs(15);
        while !done() {
            assert!(std::time::Instant::now() < deadline, "not reached: {what}");
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    }

    fn dialer(
        endpoint: &Arc<PhoneEndpoint>,
        android: &Arc<Android>,
    ) -> (PhoneDialer, watch::Sender<bool>) {
        let front = watch::Sender::new(true);
        let dialer = PhoneDialer {
            endpoint: endpoint.clone(),
            in_front: front.subscribe(),
            multicast: Searches::new(android.clone()),
            tries: Arc::default(),
            changed: Arc::new(|| {}),
        };
        (dialer, front)
    }

    // A dial that went out and is given up counts as a failed try, one that never began does not.
    #[tokio::test]
    async fn no_dial_begins_when_the_app_left_while_the_endpoint_or_the_multicast_lock_was_awaited()
    {
        let nobody = dial_address(&public_key(&[9; 32]), &["127.0.0.1:9".parse().unwrap()]);
        for lan in [false, true] {
            let endpoint = PhoneEndpoint::new(wanted(1));
            let android = Arc::new(Android::default());
            let (dialer, front) = dialer(&endpoint, &android);
            let mut dial = dialer.dial(&nobody);
            assert!(poll_immediate(&mut dial).await.is_none(), "no endpoint yet");
            if !lan {
                front.send_replace(false);
            }
            let mut up = make(wanted(1), Arc::new(SystemClock)).await.unwrap();
            // As with Local network on, but without a search beyond this machine: the lock is what is measured.
            up.lan = lan;
            endpoint
                .slot
                .send_modify(|slot| slot.state = State::Up(Arc::new(up)));
            if lan {
                assert!(
                    poll_immediate(&mut dial).await.is_none(),
                    "the lock is asked for"
                );
                assert_eq!(android.calls(), [true]);
                front.send_replace(false);
                android.grant();
            }
            assert!(poll_immediate(&mut dial).await.is_none());
            drop(dial);
            assert_eq!(dialer.tries.of(&nobody), 0, "lan {lan}: nothing was dialed");

            front.send_replace(true);
            let mut dial = dialer.dial(&nobody);
            assert!(poll_immediate(&mut dial).await.is_none());
            android.grant();
            let _ = poll_immediate(&mut dial).await;
            drop(dial);
            assert_eq!(dialer.tries.of(&nobody), 1, "lan {lan}: the control");
        }
    }

    #[test]
    fn a_dial_of_the_pc_before_counts_for_nobody() {
        let (old, new) = (Address::new("old"), Address::new("new"));
        let tries = FailedTries::default();
        tries.begin(&old);
        assert!(tries.end(&old, false));
        assert_eq!((tries.of(&old), tries.of(&new)), (1, 0));
        tries.reset();
        tries.begin(&new);
        assert!(!tries.end(&old, false), "it ended after the PC was changed");
        assert_eq!((tries.of(&old), tries.of(&new)), (0, 0));
        assert!(tries.end(&new, false) && tries.end(&new, true));
        assert!(!tries.end(&new, true), "no change");
    }

    #[tokio::test]
    async fn a_failed_endpoint_is_tried_again_with_what_is_wanted_now() {
        let failed = Want {
            key: Err("no key".into()),
            ..wanted(1)
        };
        let endpoint = PhoneEndpoint::new(failed.clone());
        endpoint.retry_failed();
        assert_eq!(endpoint.slot.borrow().number, 0, "the first is being made");
        let clock: Arc<dyn Clock> = Arc::new(SystemClock);
        let running = tokio::spawn(endpoint.clone().run(clock, || {}));
        let is_failed = || matches!(endpoint.view(&failed), EndpointView::Failed(_));
        until("the failure", is_failed).await;

        // The person changes the key right when the network comes back.
        let (at_the_gap, new) = (endpoint.clone(), wanted(2));
        *endpoint.between.lock().unwrap() = Some(Box::new(move || at_the_gap.apply(new)));
        endpoint.network_changed().await;
        until("the new one", || {
            matches!(endpoint.view(&wanted(2)), EndpointView::Up { .. })
        })
        .await;
        endpoint.retry_failed();
        assert_eq!(endpoint.slot.borrow().number, 1, "made once");

        endpoint.apply(failed.clone());
        until("the failure", is_failed).await;
        let number = endpoint.slot.borrow().number;
        endpoint.network_changed().await;
        assert_eq!(endpoint.slot.borrow().number, number + 1, "tried again");
        running.abort();
    }
}
