//! The phone's link to its PC: the shared driver (`crate::daemon_client`) over the link adapter, and what only a phone has around it — the PC it uses and its key ([`store`]), the endpoint ([`endpoint`]), what follows each refusal ([`rule`]), the page's calls (`invokes`) and Android's word about the network (`android`).
//! - ★Another PC is another connection★ ([`PhoneLink::set_pc`], [`PhoneLink::remove_pc`]): the link ends and what the shell keeps of that PC goes first, then the change is stored, then the next one is dialed. A change that could not be stored dials the old PC again.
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
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime};

use engram_dashboard_base::sync;
use engram_dashboard_platform::process::ProcessIdentity;
use engram_dashboard_protocol::peer_id::PeerId;
use engram_dashboard_protocol::Secret;
use engram_dashboard_transport::iroh::{check_relay_url, dial_address};
use engram_dashboard_transport::{Clock, SocketEnds, SystemClock};
use tokio::runtime::Handle;
use tokio::sync::watch;

use self::endpoint::{
    EndpointView, FailedTries, MulticastLock, PhoneDialer, PhoneEndpoint, Searches, Want,
};
use self::rule::PhoneRule;
use self::store::{KeptPc, Methods, Store};
use crate::daemon_client::connection::{link_policy, AttachedSink, DAEMON};
use crate::daemon_client::link::account::CheckFailure;
use crate::daemon_client::link::endpoint::{Current, Endpoint, EndpointSource};
use crate::daemon_client::link::DaemonKey;
use crate::daemon_client::{DaemonClient, LinkParts, LinkRules};

/// The limit of one try, dial and handshake together — the link between PCs has the same.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
/// How long a write, and with it the close of a link whose other end is silent, may take: the redial on a return waits for that close.
const WRITE_DEADLINE: Duration = Duration::from_secs(2);

const MAX_PC_NAME_CHARS: usize = 64;
/// The word for the default relay servers, as in the PC's settings.
const DEFAULT_RELAY: &str = "default";

/// The phone's side of the link as the page reads it — the answer of every `phone_link_*` call and the `phone-link-changed` event. How the connection stands is
/// `ConnectionStatus`, as on a PC.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, ts_rs::TS)]
#[ts(export)]
pub(crate) struct PhoneLinkState {
    /// This phone's ID, which is added on the PC; `null` = it has no key (`problem` says why).
    pub id: Option<String>,
    /// The phone was connected to `pc` under another ID, so that PC has to add it again.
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
    /// Why the key or the settings are not what was saved, untranslated.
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
    /// Same network.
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

impl EndpointSource for StoredPc {
    fn current(&self) -> Current {
        let Some((pc, entry)) = self.store.pc_entry() else {
            return Current::NoPcAdded;
        };
        let direct: Vec<SocketAddr> = pc.address.into_iter().collect();
        Current::Live(Endpoint {
            key: DaemonKey::new(DAEMON),
            address: dial_address(pc.id.as_bytes(), &direct),
            // The key was proven by TLS; the frame carries an empty token and only its version is read.
            // ADR-0552
            credential: Some(Secret::new("")),
            // No process of this machine: the number of the stored PC, which [`AttachedSink::attached`] gets back.
            daemon: ProcessIdentity {
                pid: 0,
                start_time: entry,
            },
        })
    }

    /// The PC's key was proven by TLS.
    fn verify_server(&self, _ends: Option<SocketEnds>) -> Result<(), CheckFailure> {
        Ok(())
    }
}

impl AttachedSink for StoredPc {
    /// Off the driver, because the first connection to a PC writes the mark to disk.
    fn attached(&self, daemon: ProcessIdentity) {
        let (store, changed) = (self.store.clone(), self.changed.clone());
        tokio::task::spawn_blocking(move || {
            let before = store.connected_before();
            store.mark_connected(daemon.start_time);
            if store.connected_before() != before {
                changed();
            }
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

pub(crate) struct PhoneLink {
    store: Arc<Store>,
    endpoint: Arc<PhoneEndpoint>,
    loopback_only: bool,
    searches: Arc<Searches>,
    in_front: watch::Sender<bool>,
    hidden_at: Mutex<Option<SystemTime>>,
    network: Mutex<Option<Network>>,
    tries: Arc<FailedTries>,
    client: OnceLock<Arc<DaemonClient>>,
    /// One change of the PC, the key or the methods at a time.
    changing: Mutex<()>,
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
        Arc::new(Self {
            endpoint: PhoneEndpoint::new(want(&store, loopback_only)),
            store,
            loopback_only,
            searches: Searches::new(multicast),
            in_front: watch::Sender::new(true),
            hidden_at: Mutex::default(),
            network: Mutex::default(),
            tries: Arc::default(),
            client: OnceLock::new(),
            changing: Mutex::default(),
            events,
        })
    }

    /// The link's parts for the client, and the endpoint's task on the client's runtime. Call it once.
    pub(crate) fn parts(self: &Arc<Self>, rt: &Handle) -> LinkParts {
        let changed: Arc<dyn Fn() + Send + Sync> = {
            let link = Arc::downgrade(self);
            Arc::new(move || {
                if let Some(link) = link.upgrade() {
                    link.tell();
                }
            })
        };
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
        policy.write_deadline = WRITE_DEADLINE;
        LinkParts {
            dialer: Arc::new(PhoneDialer {
                endpoint: self.endpoint.clone(),
                in_front: self.in_front.subscribe(),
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
    pub(crate) fn attach(&self, client: Arc<DaemonClient>) {
        if self.client.set(client).is_err() {
            tracing::error!(
                module = "phone_link",
                "a second client; the first one stays"
            );
        }
    }

    pub(crate) fn state(&self) -> PhoneLinkState {
        let (endpoint, endpoint_error) = match self.endpoint.view() {
            EndpointView::Starting => (PhoneEndpointWord::Starting, None),
            EndpointView::Up => (PhoneEndpointWord::Up, None),
            EndpointView::Failed(why) => (PhoneEndpointWord::Failed, Some(why)),
        };
        let connected_before = self.store.connected_before();
        PhoneLinkState {
            id: self.store.id().map(|id| id.to_text()),
            id_changed: self.store.id_changed(),
            pc: self.store.pc().map(|pc| PhoneLinkPc {
                id: pc.id.to_text(),
                name: pc.name,
                address: pc.address.map(|address| address.to_string()),
                connected_before,
            }),
            methods: methods_out(self.store.methods()),
            endpoint,
            endpoint_error,
            online: sync::lock(&self.network).as_ref().map(|now| now.online),
            failed_tries: self.tries.now(),
            problem: self.store.key().err().or_else(|| self.store.problem()),
        }
    }

    fn tell(&self) {
        self.events.changed(&self.state());
    }

    /// Adds the PC, or changes the one there is. `Err` = the text for the row the person used; nothing changed then.
    pub(crate) fn set_pc(&self, id: &str, name: &str, address: Option<&str>) -> Result<(), String> {
        let pc = read_pc(id, name, address)?;
        let _one = sync::lock(&self.changing);
        let same = self
            .store
            .pc()
            .is_some_and(|old| (old.id, old.address) == (pc.id, pc.address));
        if same {
            let saved = self.store.set_pc(pc);
            self.tell();
            return saved;
        }
        self.on_another_pc(|| self.store.set_pc(pc))
    }

    /// Removes the PC; the phone then connects to nothing.
    pub(crate) fn remove_pc(&self) -> Result<(), String> {
        let _one = sync::lock(&self.changing);
        self.on_another_pc(|| self.store.remove_pc())
    }

    fn on_another_pc(&self, store: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
        if let Some(client) = self.client.get() {
            client.leave_daemon();
        }
        let saved = store();
        self.tries.reset();
        self.endpoint.apply(want(&self.store, self.loopback_only));
        self.tell();
        self.connect();
        saved
    }

    /// Asks the PC again after it took this phone off its list.
    pub(crate) fn ask_again(&self) -> Result<(), String> {
        let _one = sync::lock(&self.changing);
        self.store.forget_connected()?;
        self.tell();
        self.connect();
        Ok(())
    }

    pub(crate) fn set_methods(&self, methods: PhoneLinkMethods) -> Result<(), String> {
        let methods = read_methods(methods)?;
        let _one = sync::lock(&self.changing);
        let saved = self.store.set_methods(methods);
        self.endpoint.apply(want(&self.store, self.loopback_only));
        self.tell();
        saved
    }

    /// Gives the phone a new ID. The PC has to add it again.
    pub(crate) fn new_id(&self) -> Result<(), String> {
        let _one = sync::lock(&self.changing);
        let made = self.store.new_key();
        self.endpoint.apply(want(&self.store, self.loopback_only));
        self.tell();
        if made.is_ok() {
            self.connect();
        }
        made
    }

    /// Dials now unless the link is up; the answer shows as the connection's status.
    fn connect(&self) {
        if let Some(client) = self.client.get() {
            client.ensure_in_background();
        }
    }

    /// The app came to the front (`true`) or left it.
    pub(crate) fn front(&self, in_front: bool) {
        self.front_at(in_front, SystemTime::now());
    }

    fn front_at(&self, in_front: bool, now: SystemTime) {
        if self.in_front.send_replace(in_front) == in_front {
            return;
        }
        let mut hidden_at = sync::lock(&self.hidden_at);
        if !in_front {
            *hidden_at = Some(now);
            drop(hidden_at);
            if let Some(client) = self.client.get() {
                client.app_hidden();
            }
            return;
        }
        // A clock that was set back says nothing about the time away, so the link is taken for old.
        let away = hidden_at.take().map_or(Duration::ZERO, |at| {
            now.duration_since(at).unwrap_or(Duration::MAX)
        });
        drop(hidden_at);
        self.look_again(move |client| client.app_in_front(away));
    }

    /// Android's word about the network. The first one is where the phone starts from, no change.
    fn network(&self, now: Network) {
        let before = sync::lock(&self.network).replace(now.clone());
        if before.as_ref() == Some(&now) {
            return;
        }
        self.tell();
        if before.is_some() && now.online {
            tracing::info!(module = "phone_link", "the network changed");
            self.look_again(|client| client.network_changed());
        }
    }

    /// Lets the adapter look at the phone's networks, then `then` dials what waits.
    fn look_again(&self, then: impl FnOnce(&DaemonClient) + Send + 'static) {
        let Some(client) = self.client.get().cloned() else {
            return;
        };
        let endpoint = self.endpoint.clone();
        client.rt.clone().spawn(async move {
            endpoint.network_changed().await;
            then(&client);
        });
    }
}

fn want(store: &Store, loopback_only: bool) -> Want {
    Want {
        key: store.key(),
        methods: store.methods(),
        loopback_only,
    }
}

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
