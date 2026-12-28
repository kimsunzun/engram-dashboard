//! The peer-state hub with fake connections and a fake source: who gets the broadcast, and when the app route changes.

use std::collections::VecDeque;
use std::sync::atomic::AtomicUsize;
use std::time::Duration;

use engram_dashboard_protocol::PeerAgentsPc;
use tokio::sync::mpsc;

use super::*;
use crate::test_doubles::FakeFrameSink;

struct FakeSource {
    routes: AtomicUsize,
    builds: AtomicUsize,
    /// The one PC the rows list; `None` = the list is not known yet.
    pc: Mutex<Option<String>>,
    /// Run one by one while rows are built — what happens meanwhile.
    during_rows: Mutex<VecDeque<Box<dyn FnOnce() + Send>>>,
}

impl FakeSource {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            routes: AtomicUsize::new(0),
            builds: AtomicUsize::new(0),
            pc: Mutex::new(Some("office".into())),
            during_rows: Mutex::new(VecDeque::new()),
        })
    }

    fn routes(&self) -> usize {
        self.routes.load(Ordering::SeqCst)
    }
}

impl PeerStateSource for FakeSource {
    fn state(&self, reader: Reader) -> PeerState {
        let n = self.builds.fetch_add(1, Ordering::SeqCst);
        PeerState {
            state: "ready".into(),
            reason: None,
            id: Some(match reader {
                Reader::App => format!("build-{n}"),
                Reader::Phone => format!("phone-build-{n}"),
            }),
            addresses: vec![],
            network: None,
            name: None,
            endpoint: "off".into(),
            endpoint_error: None,
            pcs: vec![],
            knocks: vec![],
            phone_access: false,
            phones: vec![],
            nearby: vec![],
            requests: vec![],
            actions: vec![],
        }
    }

    fn agents(&self) -> Option<PeerAgents> {
        let meanwhile = lock(&self.during_rows).pop_front();
        let id = lock(&self.pc).clone();
        if let Some(meanwhile) = meanwhile {
            meanwhile();
        }
        Some(PeerAgents {
            pcs: vec![PeerAgentsPc {
                id: id?,
                agents: vec![],
                omitted: 0,
            }],
        })
    }

    fn route_changed(&self) {
        self.routes.fetch_add(1, Ordering::SeqCst);
    }
}

fn conn(hub: &PeerStateHub, id: ConnId) -> mpsc::Receiver<Frame> {
    let (tx, rx) = mpsc::channel(16);
    hub.attach(id, &ConnOrigin::App, Arc::new(FakeFrameSink::new(tx)));
    rx
}

fn phone(hub: &PeerStateHub, id: ConnId) -> mpsc::Receiver<Frame> {
    let (tx, rx) = mpsc::channel(16);
    let admission =
        crate::phone::admission::AdmissionBook::new().admit(crate::link::peer::testing::pc(0x77));
    hub.attach(
        id,
        &ConnOrigin::Phone(admission),
        Arc::new(FakeFrameSink::new(tx)),
    );
    rx
}

/// ADR-0553 decision 4: a phone gets the state written for a phone and the agents' rows, and with only phones subscribed the questions stay
///   with the OS dialog.
#[tokio::test]
async fn a_phone_gets_its_own_state_and_never_takes_the_questions() {
    let hub = PeerStateHub::new();
    let source = FakeSource::new();
    hub.bind(source.clone());
    let mut phone = phone(&hub, 1);
    hub.replace(1, true, true);
    assert!(!hub.takes_questions(), "only a phone is connected");
    assert_eq!(source.routes(), 0);
    hub.send_once().await;
    match events(&mut phone).as_slice() {
        [AgentEvent::PeerStateUpdated { state }, AgentEvent::PeerAgentsUpdated { .. }] => {
            assert!(state.id.as_deref().unwrap().starts_with("phone-build-"));
        }
        other => panic!("the state for a phone, then the rows: {other:?}"),
    }

    let mut app = conn(&hub, 2);
    hub.replace(2, true, false);
    assert!(hub.takes_questions());
    hub.send_once().await;
    assert!(states(&mut app)[0]
        .id
        .as_deref()
        .unwrap()
        .starts_with("build-"));
    assert!(states(&mut phone)[0]
        .id
        .as_deref()
        .unwrap()
        .starts_with("phone-build-"));
    hub.detach(2);
    assert!(!hub.takes_questions(), "the app left, the phone stays");
    assert_eq!(source.routes(), 2);
}

fn events(rx: &mut mpsc::Receiver<Frame>) -> Vec<AgentEvent> {
    let mut out = Vec::new();
    while let Ok(frame) = rx.try_recv() {
        let Frame::Text(text) = frame else {
            panic!("only text frames are sent");
        };
        out.push(serde_json::from_str(&text).expect("an event"));
    }
    out
}

fn states(rx: &mut mpsc::Receiver<Frame>) -> Vec<PeerState> {
    let mut out = Vec::new();
    while let Ok(frame) = rx.try_recv() {
        let Frame::Text(text) = frame else {
            panic!("only text frames are sent");
        };
        match serde_json::from_str::<AgentEvent>(&text).expect("an event") {
            AgentEvent::PeerStateUpdated { state } => out.push(state),
            other => panic!("only peer state is sent, got {other:?}"),
        }
    }
    out
}

#[tokio::test]
async fn the_state_goes_to_subscribed_connections_only() {
    let hub = PeerStateHub::new();
    hub.bind(FakeSource::new());
    let mut subscribed = conn(&hub, 1);
    let mut other = conn(&hub, 2);
    hub.replace(1, true, false);
    hub.send_once().await;
    assert_eq!(states(&mut subscribed).len(), 1);
    assert!(
        states(&mut other).is_empty(),
        "an unsubscribed connection gets nothing"
    );

    // Unsubscribing stops the copies.
    hub.replace(1, false, false);
    hub.send_once().await;
    assert!(states(&mut subscribed).is_empty());
}

#[tokio::test]
async fn nothing_is_built_while_nobody_subscribes() {
    let hub = PeerStateHub::new();
    let source = FakeSource::new();
    hub.bind(source.clone());
    let _rx = conn(&hub, 1);
    hub.send_once().await;
    assert_eq!(source.builds.load(Ordering::SeqCst), 0);
}

/// The id of the build a frame carries (`build-<n>`).
fn build_of(frame: Frame) -> usize {
    let Frame::Text(text) = frame else {
        panic!("only text frames are sent");
    };
    match serde_json::from_str::<AgentEvent>(&text).expect("an event") {
        AgentEvent::PeerStateUpdated { state } => state
            .id
            .and_then(|id| id.strip_prefix("build-").and_then(|n| n.parse().ok()))
            .expect("a build id"),
        other => panic!("only peer state is sent, got {other:?}"),
    }
}

/// The running task sends on a subscription and on every change, in order — each copy newer than the one before.
#[tokio::test]
async fn subscribing_and_each_change_send_the_current_state() {
    let hub = PeerStateHub::new();
    hub.bind(FakeSource::new());
    let task = tokio::spawn(hub.clone().run());
    let mut rx = conn(&hub, 1);
    hub.replace(1, true, false);
    let first = tokio::time::timeout(Duration::from_secs(10), rx.recv())
        .await
        .expect("the state on subscribing")
        .expect("open");
    let first = build_of(first);

    hub.nudge();
    let second = tokio::time::timeout(Duration::from_secs(10), rx.recv())
        .await
        .expect("the state on a change")
        .expect("open");
    let second = build_of(second);
    assert!(
        second > first,
        "the copy after a change is a newer build: {first} then {second}"
    );
    task.abort();
}

/// ADR-0468: the questions go to the app while any connection of the PC's app is subscribed (its UI built) — on screen or not.
#[test]
fn the_app_route_holds_while_any_connection_is_subscribed() {
    let hub = PeerStateHub::new();
    let source = FakeSource::new();
    hub.bind(source.clone());
    let _a = conn(&hub, 1);
    let _b = conn(&hub, 2);
    assert!(!hub.takes_questions());

    hub.replace(1, true, false);
    assert!(hub.takes_questions());
    assert_eq!(
        source.routes(),
        1,
        "the seam is told when the app starts taking the questions"
    );

    // Another connection subscribing too changes nothing; one of two closing its slot changes nothing.
    hub.replace(2, true, false);
    assert_eq!(source.routes(), 1);
    hub.replace(2, false, false);
    assert!(hub.takes_questions());
    assert_eq!(source.routes(), 1);

    // The last slot closed → the seam is told; questions go to the dialog.
    hub.replace(1, false, false);
    assert!(!hub.takes_questions());
    assert_eq!(source.routes(), 2);
}

#[test]
fn a_dropped_connection_that_took_the_questions_reroutes_them() {
    let hub = PeerStateHub::new();
    let source = FakeSource::new();
    hub.bind(source.clone());
    let _a = conn(&hub, 1);
    hub.replace(1, true, false);
    assert_eq!(source.routes(), 1);
    hub.detach(1);
    assert!(!hub.takes_questions());
    assert_eq!(source.routes(), 2);

    // A late subscription for the dropped connection does not revive it.
    hub.replace(1, true, false);
    assert!(!hub.takes_questions());
    assert_eq!(source.routes(), 2);
}

/// What a connection got, in order: `state`, or `rows:<the PC's id>`.
fn words(rx: &mut mpsc::Receiver<Frame>) -> Vec<String> {
    let mut out = Vec::new();
    while let Ok(frame) = rx.try_recv() {
        let Frame::Text(text) = frame else {
            panic!("only text frames are sent");
        };
        out.push(
            match serde_json::from_str::<AgentEvent>(&text).expect("an event") {
                AgentEvent::PeerStateUpdated { .. } => "state".to_string(),
                AgentEvent::PeerAgentsUpdated { agents } => format!("rows:{}", agents.pcs[0].id),
                other => panic!("neither the state nor the rows: {other:?}"),
            },
        );
    }
    out
}

/// ADR-0550: the rows go to the connections that asked, after the state, and again only when they changed.
#[tokio::test]
async fn the_agent_rows_go_after_the_state_and_only_when_they_changed() {
    let hub = PeerStateHub::new();
    let source = FakeSource::new();
    hub.bind(source.clone());
    let mut wants = conn(&hub, 1);
    let mut plain = conn(&hub, 2);
    hub.replace(1, true, true);
    hub.replace(2, true, false);

    hub.send_once().await;
    assert_eq!(words(&mut wants), ["state", "rows:office"]);
    assert_eq!(words(&mut plain), ["state"], "it did not ask for the rows");

    hub.send_once().await;
    assert_eq!(
        words(&mut wants),
        ["state"],
        "the same rows are not sent twice"
    );

    *lock(&source.pc) = Some("home".into());
    hub.send_once().await;
    assert_eq!(words(&mut wants), ["state", "rows:home"]);

    // Turned off and on again on the same connection: a snapshot at once, changed or not.
    hub.replace(1, true, false);
    hub.replace(1, true, true);
    hub.send_once().await;
    assert_eq!(words(&mut wants), ["state", "rows:home"]);

    // A new connection starts from a snapshot of its own.
    hub.detach(1);
    let mut again = conn(&hub, 3);
    hub.replace(3, true, true);
    hub.send_once().await;
    assert_eq!(words(&mut again), ["state", "rows:home"]);
}

/// ADR-0550: a change while the rows are built makes them old and the state due — they are dropped, and the next round sends the state
///   first and then the newest rows.
#[tokio::test]
async fn rows_never_go_ahead_of_a_state_that_is_due() {
    let hub = PeerStateHub::new();
    let source = FakeSource::new();
    hub.bind(source.clone());
    let mut rx = conn(&hub, 1);
    hub.replace(1, true, true);
    let (changed, changing) = (source.clone(), hub.clone());
    lock(&source.during_rows).push_back(Box::new(move || {
        *lock(&changed.pc) = Some("home".into());
        changing.nudge();
    }));

    hub.send_once().await;
    assert_eq!(
        words(&mut rx),
        ["state"],
        "the rows built meanwhile are dropped"
    );
    hub.send_once().await;
    assert_eq!(words(&mut rx), ["state", "rows:home"]);
}

/// ADR-0550: asking for the rows brings them at once through the running task, and does not route the questions to the app.
#[tokio::test]
async fn asking_for_the_rows_alone_sends_them_and_routes_no_question() {
    let hub = PeerStateHub::new();
    hub.bind(FakeSource::new());
    let task = tokio::spawn(hub.clone().run());
    let mut rx = conn(&hub, 1);
    hub.replace(1, false, true);
    let frame = tokio::time::timeout(Duration::from_secs(10), rx.recv())
        .await
        .expect("the rows on asking")
        .expect("open");
    let Frame::Text(text) = frame else {
        panic!("only text frames are sent");
    };
    assert!(matches!(
        serde_json::from_str::<AgentEvent>(&text).expect("an event"),
        AgentEvent::PeerAgentsUpdated { .. }
    ));
    assert!(!hub.takes_questions());
    task.abort();
}

/// ADR-0550: while the peer link still loads the list is not known — nothing is sent (an empty snapshot would say "no agent anywhere"),
///   and the first rows go once it is.
#[tokio::test]
async fn no_rows_go_while_the_list_is_not_known_yet() {
    let hub = PeerStateHub::new();
    let source = FakeSource::new();
    *lock(&source.pc) = None;
    hub.bind(source.clone());
    let mut rx = conn(&hub, 1);
    hub.replace(1, true, true);
    hub.send_once().await;
    assert_eq!(words(&mut rx), ["state"]);
    *lock(&source.pc) = Some("office".into());
    hub.send_once().await;
    assert_eq!(words(&mut rx), ["state", "rows:office"]);
}
