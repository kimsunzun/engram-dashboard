//! What the driver sends to the windows' output Channels, written into one record with the events the frontend gets — the order between the two
//! is what the page relies on (`output_batch`, module doc of `connection.rs`).
// ADR-0560

use super::*;

/// The window of [`Stage::fence`].
const FENCE: &str = "fence";

/// One frame as the record writes it: its seq, a replay marker as `m<generation>`.
fn frame_word(frame: &[u8]) -> String {
    let number = u64::from_be_bytes(frame[21..29].try_into().unwrap());
    match frame[0] {
        MARKER_TAG => format!("m{number}"),
        _ => number.to_string(),
    }
}

/// Registers `label` with a Channel that writes one line per message into `events`: `output:<name>:<frame>,<frame>`.
fn record_window(
    windows: &WindowChannelRegistry,
    events: &Arc<RecordingEvents>,
    label: &str,
    name: &'static str,
) {
    let events = events.clone();
    let channel = Channel::new(move |body| {
        if let InvokeResponseBody::Raw(message) = body {
            let frames: Vec<String> = frames_in(&message).iter().map(|f| frame_word(f)).collect();
            events.record(format!("output:{name}:{}", frames.join(",")));
        }
        Ok(())
    });
    register_window(windows, label.to_owned(), channel);
}

fn line(agent: AgentId, seq: u64) -> Vec<u8> {
    encode_terminal_frame(agent, 1, seq, b"a printed line")
}

/// A connected client whose main window shows `agent`. The clock stands, so a wait ends only when the test moves it.
struct Stage {
    h: Harness,
    endpoint: Arc<MemoryEndpoint>,
    agent: AgentId,
    /// Shown by the window [`FENCE`] alone.
    fence: AgentId,
}

impl Stage {
    async fn new() -> Self {
        let h = Harness::new(live());
        let endpoint = h.connected().await;
        let (agent, fence) = (AgentId::new_v4(), AgentId::new_v4());
        record_window(&h.client.registry, &h.events, MAIN_WINDOW_LABEL, "main");
        record_window(&h.client.registry, &h.events, FENCE, FENCE);
        h.client
            .router
            .show_for_test(&[(agent, &[MAIN_WINDOW_LABEL]), (fence, &[FENCE])]);
        Self {
            h,
            endpoint,
            agent,
            fence,
        }
    }

    fn print(&self, seqs: std::ops::RangeInclusive<u64>) {
        for seq in seqs {
            self.endpoint.push(Frame::Binary(line(self.agent, seq)));
        }
    }

    /// Returns once the driver took everything the daemon pushed before: the first output of a window with no wait goes out at once,
    /// behind what came before it, and ends no other window's wait. Once per test — the clock stands.
    async fn taken(&self) {
        self.endpoint.push(Frame::Binary(line(self.fence, 0)));
        self.until("output:fence:0").await;
    }

    async fn until(&self, line: &str) {
        wait_for(line, || self.h.events.seen().iter().any(|l| l == line)).await;
    }

    /// Ends the running wait, once its timer is armed.
    async fn end_the_wait(&self) {
        wait_for("the output timer is armed", || {
            self.h.clock.sleeper_due_in(OUTPUT_WAIT)
        })
        .await;
        self.h.clock.advance(OUTPUT_WAIT);
    }

    /// The record behind the connect, without the fence.
    fn record(&self) -> Vec<String> {
        record_of(&self.h.events)
    }
}

fn record_of(events: &RecordingEvents) -> Vec<String> {
    events
        .seen()
        .into_iter()
        .filter(|line| line != "status:connected:none" && !line.starts_with("output:fence:"))
        .collect()
}

#[tokio::test]
async fn a_burst_becomes_two_messages_in_order_the_second_when_the_wait_ends() {
    let s = Stage::new().await;
    s.print(0..=9);
    s.taken().await;
    assert_eq!(s.record(), ["output:main:0"], "the first at once");
    s.end_the_wait().await;
    s.until("output:main:1,2,3,4,5,6,7,8,9").await;
    assert_eq!(s.record().len(), 2, "{:?}", s.record());
}

// The page stops showing an agent once it left the roster; an agent that ended has no replay to repair a lost tail.
#[tokio::test]
async fn an_agent_that_prints_and_exits_at_once_has_its_output_out_before_its_status_and_the_roster(
) {
    let s = Stage::new().await;
    s.print(0..=3);
    s.endpoint.push(text(&AgentEvent::StatusChanged {
        agent_id: s.agent,
        status: AgentStatus::Killed,
        epoch: 1,
    }));
    s.print(4..=5);
    s.endpoint
        .push(text(&AgentEvent::AgentListUpdated { agents: vec![] }));
    s.until("agent_list:0").await;
    let mut record = s.record();
    record.retain(|line| !line.starts_with("names:"));
    assert_eq!(
        record,
        [
            "output:main:0".to_owned(),
            "output:main:1,2,3".to_owned(),
            format!("agent_status:{}:Killed:1", s.agent),
            "output:main:4,5".to_owned(),
            "agent_list:0".to_owned(),
        ]
    );
}

#[tokio::test]
async fn output_before_a_disconnect_is_out_before_the_page_hears_of_it() {
    let s = Stage::new().await;
    s.print(0..=3);
    s.endpoint.close();
    s.until("status:reconnecting:none").await;
    assert_eq!(
        s.record(),
        [
            "output:main:0",
            "output:main:1,2,3",
            "status:reconnecting:none"
        ]
    );
}

// The page drops what it holds of the daemon it left; output of that daemon must not come behind it.
#[tokio::test]
async fn output_of_a_daemon_that_is_left_is_out_before_the_page_hears_of_the_change() {
    let s = Stage::new().await;
    s.print(0..=3);
    s.taken().await;
    let changed =
        s.h.client
            .replace_link(LinkChange::AnotherDaemon, Box::new(|| ()));
    changed.await.unwrap();
    let mut record = s.record();
    record.retain(|line| line.starts_with("output:") || line == "daemon_replaced");
    assert_eq!(
        record,
        ["output:main:0", "output:main:1,2,3", "daemon_replaced"]
    );
}

#[tokio::test]
async fn a_replay_marker_stands_behind_the_replay_and_before_the_live_output_after_it() {
    let s = Stage::new().await;
    let generation = s.h.client.request_replay(s.agent).await.expect("written");
    s.endpoint.push(text(&ack(s.agent, 1)));
    s.print(0..=2);
    s.endpoint.push(text(&AgentEvent::ReplayComplete {
        agent_id: s.agent,
        epoch: 1,
    }));
    s.print(3..=4);
    s.taken().await;
    s.end_the_wait().await;
    let last = format!("output:main:m{generation},3,4");
    s.until(&last).await;
    assert_eq!(
        s.record(),
        ["output:main:0", "output:main:1,2", last.as_str()]
    );
}

#[tokio::test]
async fn an_answer_to_a_request_comes_after_the_output_before_it() {
    let s = Stage::new().await;
    s.print(0..=2);
    s.taken().await;
    assert_eq!(s.record(), ["output:main:0"]);
    s.h.client.request_replay(s.agent).await.expect("written");
    assert_eq!(s.record(), ["output:main:0", "output:main:1,2"]);
}

#[tokio::test]
async fn what_waits_when_the_client_goes_is_still_sent() {
    let s = Stage::new().await;
    s.print(0..=2);
    s.taken().await;
    let Stage { h, endpoint, .. } = s;
    // The link stays up: only the driver's end can send.
    let Harness {
        client,
        daemon,
        events,
        net,
        clock,
        ..
    } = h;
    drop((client, daemon));
    wait_for("the tail", || {
        record_of(&events) == ["output:main:0", "output:main:1,2"]
    })
    .await;
    drop((endpoint, net, clock));
}

#[tokio::test]
async fn the_output_timer_runs_only_while_a_wait_does() {
    let s = Stage::new().await;
    let_the_actor_run().await;
    let idle = s.h.clock.sleepers();
    assert!(!s.h.clock.sleeper_due_in(OUTPUT_WAIT));

    s.print(0..=1);
    s.until("output:main:0").await;
    s.end_the_wait().await;
    s.until("output:main:1").await;
    // The message that left opened a new wait; nothing comes in it.
    s.end_the_wait().await;
    wait_for("only the link's own timers", || {
        s.h.clock.sleepers() == idle
    })
    .await;
    // The count also falls for the moment between a timer that fired and the next one armed.
    let_the_actor_run().await;
    assert_eq!(s.h.clock.sleepers(), idle);
}

#[tokio::test]
async fn a_window_registered_again_during_the_wait_gets_the_waiting_output() {
    let s = Stage::new().await;
    s.print(0..=2);
    s.taken().await;
    record_window(
        &s.h.client.registry,
        &s.h.events,
        MAIN_WINDOW_LABEL,
        "main after its reload",
    );
    s.end_the_wait().await;
    s.until("output:main after its reload:1,2").await;
    assert_eq!(s.record().len(), 2, "{:?}", s.record());
}

#[tokio::test]
async fn a_window_whose_channel_fails_is_removed_and_the_others_get_their_output() {
    let s = Stage::new().await;
    s.h.client
        .router
        .show_for_test(&[(s.agent, &[MAIN_WINDOW_LABEL, POPUP]), (s.fence, &[FENCE])]);
    record_window(&s.h.client.registry, &s.h.events, POPUP, "popup");
    // Main's webview goes away behind the first message.
    let sends = Arc::new(AtomicUsize::new(0));
    let counted = sends.clone();
    register_window(
        &s.h.client.registry,
        MAIN_WINDOW_LABEL.to_owned(),
        Channel::new(move |_| match counted.fetch_add(1, Ordering::SeqCst) {
            0 => Ok(()),
            _ => Err(tauri::Error::WebviewNotFound),
        }),
    );
    s.print(0..=2);
    s.taken().await;
    s.end_the_wait().await;
    s.until("output:popup:1,2").await;
    s.print(3..=3);
    s.end_the_wait().await;
    s.until("output:popup:3").await;
    assert_eq!(sends.load(Ordering::SeqCst), 2, "none after the failed one");
    assert!(!s
        .h
        .client
        .registry
        .lock()
        .unwrap()
        .contains_key(MAIN_WINDOW_LABEL));
}

/// A bench with one connection open and `output:main:1` waiting.
fn bench_with_waiting_output() -> (Bench, HandleToken) {
    let mut b = Bench::new();
    let agent = AgentId::new_v4();
    let token = b.add();
    let connected = bench_connected(&b, Generation(1));
    bench_route(&mut b, token, connected);
    b.driver.router.set_visible_agents_for_test(&[agent]);
    record_window(&b.driver.windows, &b.events, MAIN_WINDOW_LABEL, "main");
    for seq in 0..=1 {
        let frame = bench_message(&b, Generation(1), ShellIn::Output(line(agent, seq)));
        bench_route(&mut b, token, frame);
    }
    assert_eq!(record_of(&b.events), ["output:main:0"]);
    (b, token)
}

#[tokio::test]
async fn a_connection_dropped_for_an_unreadable_frame_has_its_waiting_output_out_first() {
    let (mut b, token) = bench_with_waiting_output();
    let short = bench_message(&b, Generation(1), ShellIn::Output(vec![0; 3]));
    bench_route(&mut b, token, short);
    assert_eq!(b.driver.dropping, Some(Generation(1)));
    assert_eq!(record_of(&b.events), ["output:main:0", "output:main:1"]);
}

#[tokio::test]
async fn a_first_answer_comes_after_the_output_before_it() {
    let (mut b, token) = bench_with_waiting_output();
    b.driver.answer_first_with(token, Ok(()));
    assert_eq!(record_of(&b.events), ["output:main:0", "output:main:1"]);
}
