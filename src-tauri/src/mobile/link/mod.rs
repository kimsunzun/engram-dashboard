//! The phone's link to its PC: the shared driver (`crate::daemon_client`) over the link adapter, and what only a phone has around it — the PC it uses and its key ([`store`]), the endpoint ([`endpoint`]), what follows each refusal ([`rule`]), the page's calls (`invokes`) and Android's word about the network (`android`).
//! - ★Another PC is another connection★ ([`PhoneLink::set_pc`], [`PhoneLink::remove_pc`]): the change is written first, and one that could not be written changes nothing, the link included. Then
//!   one step of the driver ends the link and what the shell keeps of that PC, takes the change over and dials the next one ([`PhoneLink::take_over`]).
//! - ★The page gets one snapshot with a number★ ([`PhoneLinkState::version`]): read under one lock at a time and handed out by one task, in order.
//! - ★What Android says goes one way★ ([`Signal`]): leaving the front, coming back and a new network reach the driver in the order they came. Leaving also holds the next dial at once
//!   ([`PhoneDialer`]); coming back lets it go when the driver has heard of it.
//! - Tabs belong to the phone, not to the PC: nothing here touches the layout.
//! - ★Time away is measured with the wall clock★: the monotonic one stands still while the phone sleeps.
// ADR-0551 · ADR-0552 · ADR-0554

#[cfg(not(test))]
mod android;
mod endpoint;
#[cfg(not(test))]
pub(super) mod invokes;
mod rule;
mod store;
#[cfg(test)]
mod tests;

#[cfg(not(test))]
pub(super) use self::android::{front, start};

use std::net::SocketAddr;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, SystemTime};

use engram_dashboard_base::sync;
use engram_dashboard_platform::process::ProcessIdentity;
use engram_dashboard_protocol::peer_id::PeerId;
use engram_dashboard_protocol::Secret;
use engram_dashboard_transport::iroh::{check_relay_url, dial_address};
use engram_dashboard_transport::{Address, Clock, SocketEnds, SystemClock};
use tokio::runtime::Handle;
use tokio::sync::{mpsc, watch};

use self::endpoint::{
    EndpointView, FailedTries, MulticastLock, PhoneDialer, PhoneEndpoint, Searches, Want,
};
use self::rule::PhoneRule;
use self::store::{Edit, KeptPc, Link, Methods, Store, View, Written};
use crate::daemon_client::connection::{link_policy, AttachedSink, DAEMON};
use crate::daemon_client::link::account::CheckFailure;
use crate::daemon_client::link::endpoint::{Current, Endpoint, EndpointSource};
use crate::daemon_client::link::DaemonKey;
use crate::daemon_client::{DaemonClient, LinkChange, LinkParts, LinkRules};

/// The limit of one try, dial and handshake together — the link between PCs has the same.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);

const MAX_PC_NAME_CHARS: usize = 64;
/// The word for the default relay servers, as in the PC's settings.
const DEFAULT_RELAY: &str = "default";

/// The phone's side of the link as the page reads it — the answer of every `phone_link_*` call and the `phone-link-changed` event. How the connection stands is
/// `ConnectionStatus`, as on a PC.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, ts_rs::TS)]
#[ts(export)]
pub(crate) struct PhoneLinkState {
    /// Goes up with every change of the rest. An answer and an event can cross on their way to the page: the one with the lower number is older and is dropped.
    #[ts(type = "number")]
    pub version: u64,
    /// This phone's ID, which is added on the PC; `null` = it has no key (`problem` says why).
    pub id: Option<String>,
    /// `pc` was given another ID than the phone has now, connected or not, so that PC has to add it (again).
    pub id_changed: bool,
    /// The PC it uses; `null` = none added.
    pub pc: Option<PhoneLinkPc>,
    pub methods: PhoneLinkMethods,
    pub endpoint: PhoneEndpointWord,
    /// Why `endpoint` is `failed`, untranslated.
    pub endpoint_error: Option<String>,
    /// Whether Android reports a network; `null` = it has not said yet.
    pub online: Option<bool>,
    /// Tries in a row that did not reach the PC.
    pub failed_tries: u32,
    /// What went wrong with the key, the settings, the note that `pc` let the phone in or the last search on the same network, a new ID in place of a lost or damaged key included; untranslated.
    pub problem: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, ts_rs::TS)]
#[ts(export)]
pub(crate) struct PhoneLinkPc {
    pub id: String,
    pub name: String,
    /// `ip:port`, tried beside what the methods find.
    pub address: Option<String>,
    /// It let this phone in before, under the ID the phone has now.
    pub connected_before: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, ts_rs::TS)]
#[ts(export)]
pub(crate) struct PhoneLinkMethods {
    /// Local network.
    pub lan: bool,
    pub relay_on: bool,
    /// `default` or a URL — kept while `relay_on` is off. The PC has to use the same one.
    pub relay: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, ts_rs::TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub(crate) enum PhoneEndpointWord {
    Starting,
    Up,
    Failed,
}

/// Gets every change of [`PhoneLinkState`].
pub(crate) trait PhoneLinkEvents: Send + Sync {
    fn changed(&self, state: &PhoneLinkState);
}

/// Where the connection's dials find the PC, and who hears that it let the phone in.
struct StoredPc {
    store: Arc<Store>,
    changed: Arc<dyn Fn() + Send + Sync>,
}

/// Where the adapter dials `pc`.
fn address_of(pc: &KeptPc) -> Address {
    let direct: Vec<SocketAddr> = pc.address.into_iter().collect();
    dial_address(pc.id.as_bytes(), &direct)
}

impl EndpointSource for StoredPc {
    fn current(&self) -> Current {
        let Some((pc, admission)) = self.store.pc_entry() else {
            return Current::NoPcAdded;
        };
        Current::Live(Endpoint {
            key: DaemonKey::new(DAEMON),
            address: address_of(&pc),
            // The key was proven by TLS; the frame carries an empty token and only its version is read.
            // ADR-0552
            credential: Some(Secret::new("")),
            // No process of this machine: the number of what the phone asks for, which [`AttachedSink::attached`] gets back.
            daemon: ProcessIdentity {
                pid: 0,
                start_time: admission,
            },
        })
    }

    /// The PC's key was proven by TLS.
    fn verify_server(&self, _ends: Option<SocketEnds>) -> Result<(), CheckFailure> {
        Ok(())
    }
}

impl AttachedSink for StoredPc {
    /// The mark counts from here, in the driver's step: a refusal routed next is read against it. Only its way to the disk is off the driver.
    fn attached(&self, daemon: ProcessIdentity) {
        if !self.store.connected(daemon.start_time) {
            return;
        }
        (self.changed)();
        let (store, changed) = (self.store.clone(), self.changed.clone());
        tokio::task::spawn_blocking(move || {
            store.save_mark();
            changed();
        });
    }
}

/// What Android last said about the network.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Network {
    online: bool,
    /// Which one, and with which addresses. Opaque; compared only.
    which: String,
}

/// What Android said, on its way to the driver.
#[derive(Debug)]
enum Signal {
    Hidden,
    Back {
        away: Duration,
    },
    OtherNetwork,
    /// Answered when everything before it was handed on.
    #[cfg(test)]
    Checkpoint(tokio::sync::oneshot::Sender<()>),
}

struct Front {
    in_front: bool,
    hidden_at: Option<SystemTime>,
}

struct Driver {
    client: Arc<DaemonClient>,
    signals: mpsc::UnboundedSender<Signal>,
}

pub(crate) struct PhoneLink {
    store: Arc<Store>,
    endpoint: Arc<PhoneEndpoint>,
    loopback_only: bool,
    searches: Arc<Searches>,
    /// Held while a signal about the front is sent, so the signals keep the order of the words.
    front: Mutex<Front>,
    /// Whether a dial may begin.
    may_dial: watch::Sender<bool>,
    network: Mutex<Option<Network>>,
    tries: Arc<FailedTries>,
    driver: OnceLock<Driver>,
    shown: watch::Sender<PhoneLinkState>,
    events: Arc<dyn PhoneLinkEvents>,
}

impl PhoneLink {
    /// Reads what is kept in `dir`. Nothing is bound or dialed before [`Self::parts`]. `loopback_only` = 127.0.0.1 only, for tests.
    fn open(
        dir: &Path,
        multicast: Arc<dyn MulticastLock>,
        events: Arc<dyn PhoneLinkEvents>,
        loopback_only: bool,
    ) -> Arc<Self> {
        let store = Store::open(dir);
        let view = store.view();
        let endpoint = PhoneEndpoint::new(want(&view, loopback_only));
        let first = snapshot(view, &endpoint, loopback_only, None, 0);
        Arc::new(Self {
            store,
            endpoint,
            loopback_only,
            searches: Searches::new(multicast),
            front: Mutex::new(Front {
                in_front: true,
                hidden_at: None,
            }),
            may_dial: watch::Sender::new(true),
            network: Mutex::default(),
            tries: Arc::default(),
            driver: OnceLock::new(),
            shown: watch::Sender::new(first),
            events,
        })
    }

    /// The link's parts for the client, and the endpoint's task on the client's runtime. Call it once.
    pub(crate) fn parts(self: &Arc<Self>, rt: &Handle) -> LinkParts {
        let changed: Arc<dyn Fn() + Send + Sync> = {
            let link = Arc::downgrade(self);
            Arc::new(move || {
                if let Some(link) = link.upgrade() {
                    link.refresh();
                }
            })
        };
        let (mut shown, events) = (self.shown.subscribe(), self.events.clone());
        rt.spawn(async move {
            while shown.changed().await.is_ok() {
                let state = shown.borrow_and_update().clone();
                events.changed(&state);
            }
        });
        let told = changed.clone();
        rt.spawn(
            self.endpoint
                .clone()
                .run(Arc::new(SystemClock) as Arc<dyn Clock>, move || told()),
        );
        let stored = Arc::new(StoredPc {
            store: self.store.clone(),
            changed: changed.clone(),
        });
        let mut policy = link_policy();
        policy.connect_timeout = CONNECT_TIMEOUT;
        LinkParts {
            dialer: Arc::new(PhoneDialer {
                endpoint: self.endpoint.clone(),
                in_front: self.may_dial.subscribe(),
                multicast: self.searches.clone(),
                tries: self.tries.clone(),
                changed,
            }),
            source: stored.clone(),
            attached: stored,
            rules: LinkRules {
                refusals: Arc::new(PhoneRule {
                    store: self.store.clone(),
                }),
                policy,
            },
        }
    }

    /// The client on these parts. Call it once, before the page can ask for anything.
    pub(crate) fn attach(self: &Arc<Self>, client: Arc<DaemonClient>) {
        let (signals, heard) = mpsc::unbounded_channel();
        let driver = Driver {
            client: client.clone(),
            signals,
        };
        let front = sync::lock(&self.front);
        if self.driver.set(driver).is_err() {
            tracing::error!(
                module = "phone_link",
                "a second client; the first one stays"
            );
            return;
        }
        // What was said before there was a driver to hear it.
        self.may_dial.send_replace(front.in_front);
        if !front.in_front {
            self.signal(Signal::Hidden);
        }
        let link = Arc::downgrade(self);
        client.rt.clone().spawn(hear(link, client, heard));
    }

    /// The state now. Every reader gets the same snapshot under the same number.
    pub(crate) fn state(&self) -> PhoneLinkState {
        self.refresh();
        self.shown.borrow().clone()
    }

    /// Takes the snapshot again; a changed one goes to the page.
    fn refresh(&self) {
        // Taken inside, so two that run at once cannot leave the older one standing.
        self.shown.send_if_modified(|shown| {
            let online = sync::lock(&self.network).as_ref().map(|now| now.online);
            let view = self.store.view();
            let tries = view
                .pc
                .as_ref()
                .map_or(0, |pc| self.tries.of(&address_of(pc)));
            let mut now = snapshot(view, &self.endpoint, self.loopback_only, online, tries);
            now.version = shown.version;
            if now == *shown {
                return false;
            }
            now.version += 1;
            *shown = now;
            true
        });
    }

    /// Adds the PC, or changes the one there is. `Err` = the text for the row the person used; nothing changed then. Blocks for the file and the driver's step, as every change below.
    pub(crate) fn set_pc(
        self: &Arc<Self>,
        id: &str,
        name: &str,
        address: Option<&str>,
    ) -> Result<(), String> {
        let pc = read_pc(id, name, address)?;
        self.change(Edit::Pc(pc))
    }

    /// Removes the PC; the phone then connects to nothing.
    pub(crate) fn remove_pc(self: &Arc<Self>) -> Result<(), String> {
        self.change(Edit::NoPc)
    }

    /// Asks the PC again after it took this phone off its list.
    pub(crate) fn ask_again(self: &Arc<Self>) -> Result<(), String> {
        self.change(Edit::AskAgain)
    }

    pub(crate) fn set_methods(self: &Arc<Self>, methods: PhoneLinkMethods) -> Result<(), String> {
        self.change(Edit::Methods(read_methods(methods)?))
    }

    /// Gives the phone a new ID. The PC has to add it again.
    pub(crate) fn new_id(self: &Arc<Self>) -> Result<(), String> {
        self.store.new_key(|written| self.take_over(written))
    }

    fn change(self: &Arc<Self>, edit: Edit) -> Result<(), String> {
        self.store.change(edit, |written| self.take_over(written))
    }

    /// Makes a change that is on disk the one everything reads. When it is about whom the phone asks, and as whom, that is one step of the driver: no connect falls in between, and nothing of the
    /// link before comes after.
    // ADR-0554
    fn take_over(self: &Arc<Self>, written: Written) {
        let Written { link, take_over } = written;
        let phone = self.clone();
        let step = move || {
            take_over();
            if link != Link::Stays {
                phone.tries.reset();
            }
            phone
                .endpoint
                .apply(want(&phone.store.view(), phone.loopback_only));
            phone.refresh();
        };
        let what = match link {
            Link::Stays => None,
            Link::AskAnew => Some(LinkChange::AskAnew),
            Link::AnotherPc => Some(LinkChange::AnotherDaemon),
        };
        match (what, self.driver.get()) {
            (Some(what), Some(driver)) => {
                let done = driver.client.replace_link(what, Box::new(step));
                if done.blocking_recv().is_err() {
                    tracing::warn!(
                        module = "phone_link",
                        "the link ended before the change took effect; it is saved"
                    );
                }
            }
            _ => step(),
        }
    }

    /// A person asks now, so an endpoint that failed gets another try. Every change above does the same ([`PhoneEndpoint::apply`]).
    pub(super) fn retry_failed_endpoint(&self) {
        self.endpoint.retry_failed();
    }

    /// The app came to the front (`true`) or left it.
    pub(crate) fn front(&self, in_front: bool) {
        self.front_at(in_front, SystemTime::now());
    }

    fn front_at(&self, in_front: bool, now: SystemTime) {
        let mut front = sync::lock(&self.front);
        if std::mem::replace(&mut front.in_front, in_front) == in_front {
            return;
        }
        if !in_front {
            front.hidden_at = Some(now);
            self.may_dial.send_replace(false);
            self.signal(Signal::Hidden);
            return;
        }
        // A clock that was set back says nothing about the time away, so the link is taken for old.
        let away = front.hidden_at.take().map_or(Duration::ZERO, |at| {
            now.duration_since(at).unwrap_or(Duration::MAX)
        });
        self.signal(Signal::Back { away });
    }

    /// Android's word about the network. The first one is where the phone starts from, no change.
    fn network(&self, now: Network) {
        let changed = {
            let mut network = sync::lock(&self.network);
            let before = network.replace(now.clone());
            let changed = before.as_ref() != Some(&now);
            if changed && before.is_some() && now.online {
                tracing::info!(module = "phone_link", "the network changed");
                self.signal(Signal::OtherNetwork);
            }
            changed
        };
        if changed {
            self.refresh();
        }
    }

    #[cfg(test)]
    fn after_the_words(&self, done: tokio::sync::oneshot::Sender<()>) {
        self.signal(Signal::Checkpoint(done));
    }

    fn signal(&self, signal: Signal) {
        if let Some(driver) = self.driver.get() {
            let _ = driver.signals.send(signal);
        }
    }
}

/// Hands Android's words to the driver one after the other. Before a dial the adapter looks at the phone's networks again.
async fn hear(
    link: Weak<PhoneLink>,
    client: Arc<DaemonClient>,
    mut signals: mpsc::UnboundedReceiver<Signal>,
) {
    while let Some(signal) = signals.recv().await {
        let away = match signal {
            Signal::Hidden => {
                client.app_hidden();
                continue;
            }
            Signal::Back { away } => Some(away),
            Signal::OtherNetwork => None,
            #[cfg(test)]
            Signal::Checkpoint(done) => {
                let _ = done.send(());
                continue;
            }
        };
        let Some(link) = link.upgrade() else {
            return;
        };
        link.endpoint.network_changed().await;
        match away {
            Some(away) => {
                // Before a dial may begin: the driver takes the link that is up now for the old one.
                client.app_in_front(away);
                let front = sync::lock(&link.front);
                if front.in_front {
                    link.may_dial.send_replace(true);
                }
            }
            None => client.network_changed(),
        }
    }
}

/// The state as read from its parts, each under its own lock: what belongs together (PC, key, mark, methods) is one part, the endpoint answers for the key and the methods of that part only,
/// and the tries for its PC.
fn snapshot(
    view: View,
    endpoint: &PhoneEndpoint,
    loopback_only: bool,
    online: Option<bool>,
    failed_tries: u32,
) -> PhoneLinkState {
    let mut search_problem = None;
    let (endpoint, endpoint_error) = match endpoint.view(&want(&view, loopback_only)) {
        EndpointView::Starting => (PhoneEndpointWord::Starting, None),
        EndpointView::Up { search_error } => {
            search_problem =
                search_error.map(|why| format!("the local network could not be searched: {why}"));
            (PhoneEndpointWord::Up, None)
        }
        EndpointView::Failed(why) => (PhoneEndpointWord::Failed, Some(why)),
    };
    let problems: Vec<String> = view.problem.into_iter().chain(search_problem).collect();
    PhoneLinkState {
        version: 0,
        id: view.id.map(|id| id.to_text()),
        id_changed: view.id_changed,
        pc: view.pc.map(|pc| PhoneLinkPc {
            id: pc.id.to_text(),
            name: pc.name,
            address: pc.address.map(|address| address.to_string()),
            connected_before: view.connected_before,
        }),
        methods: methods_out(view.methods),
        endpoint,
        endpoint_error,
        online,
        failed_tries,
        problem: (!problems.is_empty()).then(|| problems.join("; ")),
    }
}

fn want(view: &View, loopback_only: bool) -> Want {
    Want {
        key: view.key.clone(),
        methods: view.methods.clone(),
        loopback_only,
    }
}

// The page checks the name and the address first, by the same rules (`phonePcNameError` and `isSocketAddress` in `src/slots/settings/phoneLink/linkValues.ts`): its
//   words need to know the field.
fn read_pc(id: &str, name: &str, address: Option<&str>) -> Result<KeptPc, String> {
    let id = PeerId::parse(id.trim()).map_err(|e| e.to_string())?;
    let name = name.trim();
    if name.is_empty()
        || name.chars().count() > MAX_PC_NAME_CHARS
        || name.chars().any(char::is_control)
    {
        return Err(format!(
            "the name must have 1 to {MAX_PC_NAME_CHARS} characters on one line"
        ));
    }
    let address = address
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(|text| {
            text.parse::<SocketAddr>()
                .map_err(|_| "the address is not ip:port (e.g. 192.168.0.7:47120)".to_owned())
        })
        .transpose()?;
    Ok(KeptPc::new(id, name.to_owned(), address))
}

// As above, for the relay (`isServerUrl`).
fn read_methods(methods: PhoneLinkMethods) -> Result<Methods, String> {
    let relay = methods.relay.trim();
    let relay = if relay.is_empty() || relay == DEFAULT_RELAY {
        None
    } else {
        // The endpoint's own parse, so a stored one is never refused by it.
        check_relay_url(relay)?;
        Some(relay.to_owned())
    };
    Ok(Methods {
        lan: methods.lan,
        relay_on: methods.relay_on,
        relay,
    })
}

fn methods_out(methods: Methods) -> PhoneLinkMethods {
    PhoneLinkMethods {
        lan: methods.lan,
        relay_on: methods.relay_on,
        relay: methods.relay.unwrap_or_else(|| DEFAULT_RELAY.to_owned()),
    }
}
