//! THROWAWAY soak and hostile-input tests of the peer link (never to be merged). Link layer only: real endpoints on 127.0.0.1, the mail host
//!   is a recorder. Each prints one `SOAK {json}` line.

use std::collections::{HashMap, HashSet};
use std::io::Write as _;
use std::sync::atomic::AtomicU64;
use std::sync::Mutex as StdMutex;
use std::time::Instant;

use engram_dashboard_transport::iroh::{dial_address, public_key};
use engram_dashboard_transport::{Frame, LinkRead, LinkRx, LinkTx};
use serde_json::json;

use super::*;
use crate::link::peer::directory::DirectoryBell;
use crate::link::peer::gate::MAX_KNOCKS;
use crate::link::peer::mail::{MailEnd, MailInbox, Refusal};
use crate::link::peer::soak_kit::{
    begin, body, hash, knob, lat, mem, panics, report, seed, Hop, Rng,
};
use crate::link::peer::wire::{
    encode_text, frame_of, AgentState, DirAgent, DirDelta, DirSnapshot, Mail, MailFrom, MailRow,
    Outcome, VerdictRow,
};

const AGENT: &str = "6f1c2a90-0000-4000-8000-0000000000b0";

struct Got {
    from: PeerId,
    id: String,
    to: String,
    hash: u64,
    at: Instant,
}

/// Records every mail that reaches "the daemon" and delivers it after `work_us`.
#[derive(Default)]
struct Recorder {
    got: StdMutex<Vec<Got>>,
    overdue: AtomicU64,
    work_us: AtomicU64,
    log: Option<StdMutex<std::fs::File>>,
}

impl Recorder {
    fn n(&self) -> usize {
        self.got.lock().unwrap().len()
    }
}

impl MailInbox for Recorder {
    fn mail(
        &self,
        from: PeerId,
        _pc: &str,
        mail: &Mail,
        _arrived: Instant,
    ) -> Result<Vec<VerdictRow>, Refusal> {
        let at = Instant::now();
        let h = hash(&mail.body);
        if let Some(log) = &self.log {
            let _ = log
                .lock()
                .unwrap()
                .write_all(format!("R {} {h}\n", mail.id).as_bytes());
        }
        self.got.lock().unwrap().push(Got {
            from,
            id: mail.id.clone(),
            to: mail.rows.first().map(|r| r.to.clone()).unwrap_or_default(),
            hash: h,
            at,
        });
        let work = self.work_us.load(Ordering::Acquire);
        if work > 0 {
            std::thread::sleep(Duration::from_micros(work));
        }
        Ok(mail
            .rows
            .iter()
            .map(|row| VerdictRow {
                tag: row.tag,
                outcome: Outcome::Delivered,
                recipient_id: Some(AGENT.to_string()),
                code: None,
                reason: None,
            })
            .collect())
    }
    fn reply_overdue(&self, _from: PeerId, _id: &str) {
        self.overdue.fetch_add(1, Ordering::AcqRel);
    }
    fn mail_id_ok(&self, id: &str) -> bool {
        !id.is_empty() && id.len() <= 64
    }
    fn directory(&self) -> Vec<DirAgent> {
        Vec::new()
    }
    fn row_problems(&self, rows: &[&DirAgent]) -> Vec<Option<&'static str>> {
        rows.iter().map(|_| None).collect()
    }
    fn local_ids_version(&self) -> u64 {
        0
    }
}

struct Pc {
    link: PeerLink,
    id: PeerId,
    addr: SocketAddr,
    inbox: Arc<Recorder>,
    _dir: TempDir,
}

async fn new_pc() -> Pc {
    let dir = TempDir::new();
    let inbox = Arc::new(Recorder::default());
    let host = Host {
        mail: inbox.clone(),
        bell: DirectoryBell::new(),
    };
    let (link, id, addr) = test_pc(&dir, Some(host)).await;
    Pc {
        link,
        id,
        addr,
        inbox,
        _dir: dir,
    }
}

/// B dials A (at `via`, when given).
async fn new_pair(via: Option<SocketAddr>) -> (Pc, Pc) {
    let (a, b) = (new_pc().await, new_pc().await);
    a.link.add(entry(b.id, "bee", None)).unwrap();
    b.link
        .add(entry(a.id, "ay", Some(via.unwrap_or(a.addr))))
        .unwrap();
    wait_online(&a.link, &b.id).await;
    wait_online(&b.link, &a.id).await;
    (a, b)
}

fn mail(id: &str, to: &str, body: String) -> Mail {
    Mail {
        id: id.to_string(),
        from: MailFrom {
            agent_id: "6f1c2a90-0000-4000-8000-0000000000a0".to_string(),
            name: "writer".to_string(),
        },
        rows: vec![MailRow {
            tag: 0,
            to: to.to_string(),
        }],
        body,
        reply_to: None,
        request: None,
    }
}

fn kind(end: &MailEnd) -> String {
    match end {
        MailEnd::Verdict(rows) => {
            let mut kinds: Vec<String> = rows
                .iter()
                .map(|r| match r.outcome {
                    Outcome::Delivered => "delivered".to_string(),
                    _ => format!("refused:{}", r.code.as_deref().unwrap_or("-")),
                })
                .collect();
            kinds.dedup();
            kinds.join("+")
        }
        MailEnd::Offline => "not_sent:offline".to_string(),
        MailEnd::Limit => "not_sent:limit".to_string(),
        MailEnd::TooLarge => "not_sent:too_large".to_string(),
        MailEnd::Unconfirmed => "unconfirmed".to_string(),
    }
}

struct Sent {
    to: String,
    seq: u64,
    hash: u64,
    at: Instant,
    ends: Vec<(String, Instant)>,
}

/// Every mail one side sent, and how it ended.
#[derive(Default, Clone)]
struct Book(Arc<StdMutex<HashMap<String, Sent>>>);

impl Book {
    fn send(&self, link: &PeerLink, to: PeerId, id: &str, seq: u64, token: &str, text: String) {
        self.0.lock().unwrap().insert(
            id.to_string(),
            Sent {
                to: token.to_string(),
                seq,
                hash: hash(&text),
                at: Instant::now(),
                ends: Vec::new(),
            },
        );
        let (book, key) = (self.0.clone(), id.to_string());
        link.send_mail(
            to,
            mail(id, token, text),
            Box::new(move |end| {
                if let Some(sent) = book.lock().unwrap().get_mut(&key) {
                    sent.ends.push((kind(&end), Instant::now()));
                }
            }),
        );
    }
    fn open(&self) -> usize {
        self.0
            .lock()
            .unwrap()
            .values()
            .filter(|s| s.ends.is_empty())
            .count()
    }
    async fn settle(&self, cap: Duration) -> usize {
        let until = Instant::now() + cap;
        while self.open() > 0 && Instant::now() < until {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        self.open()
    }
    fn ended(&self, id: &str) -> Option<String> {
        self.0
            .lock()
            .unwrap()
            .get(id)
            .and_then(|s| s.ends.first().map(|e| e.0.clone()))
    }
    fn kinds(&self) -> serde_json::Value {
        let mut n: std::collections::BTreeMap<String, u64> = Default::default();
        for s in self.0.lock().unwrap().values() {
            *n.entry(s.ends.first().map_or("NO END".into(), |e| e.0.clone()))
                .or_default() += 1;
        }
        json!(n)
    }
    /// Mail by mail against what the other side recorded (`id → hash` per arrival, in arrival order).
    fn check(&self, got: &[(String, u64)]) -> serde_json::Value {
        let sent = self.0.lock().unwrap();
        let mut times: HashMap<&str, (u32, u64)> = HashMap::new();
        for (id, h) in got {
            let e = times.entry(id).or_insert((0, *h));
            e.0 += 1;
        }
        let (mut lost, mut phantom, mut dup, mut changed, mut no_end, mut many_ends) =
            (0, 0, 0, 0, 0, 0);
        let (mut unconfirmed_arrived, mut unconfirmed_not) = (0, 0);
        for (id, s) in sent.iter() {
            let (n, h) = times.get(id.as_str()).copied().unwrap_or((0, s.hash));
            dup += u64::from(n > 1);
            changed += u64::from(h != s.hash);
            no_end += u64::from(s.ends.is_empty());
            many_ends += u64::from(s.ends.len() > 1);
            match s.ends.first().map(|e| e.0.as_str()) {
                Some("delivered") => lost += u64::from(n == 0),
                Some("unconfirmed") if n > 0 => unconfirmed_arrived += 1,
                Some("unconfirmed") => unconfirmed_not += 1,
                // "Not sent" or refused, yet it reached the other side's mail host.
                Some(_) => phantom += u64::from(n > 0),
                None => {}
            }
        }
        // Order per recipient token, as the numbers were sent.
        let mut last: HashMap<&str, u64> = HashMap::new();
        let mut inversions = 0;
        for (id, _) in got {
            if let Some(s) = sent.get(id) {
                let top = last.entry(s.to.as_str()).or_insert(0);
                if s.seq < *top {
                    inversions += 1;
                } else {
                    *top = s.seq;
                }
            }
        }
        let unknown = times.keys().filter(|id| !sent.contains_key(**id)).count();
        json!({
            "sent": sent.len(), "arrived": got.len(), "said_delivered_but_lost": lost,
            "said_not_sent_but_arrived": phantom, "duplicated": dup, "body_changed": changed,
            "no_end": no_end, "more_than_one_end": many_ends, "out_of_order": inversions,
            "unconfirmed_arrived": unconfirmed_arrived, "unconfirmed_not_arrived": unconfirmed_not, "arrived_never_sent": unknown,
        })
    }
    /// (one way, round trip) of the mails that arrived / were answered.
    fn latency(&self, got: &[Got]) -> (Vec<Duration>, Vec<Duration>) {
        let sent = self.0.lock().unwrap();
        let one = got
            .iter()
            .filter_map(|g| sent.get(&g.id).map(|s| g.at.saturating_duration_since(s.at)))
            .collect();
        let round = sent
            .values()
            .filter_map(|s| s.ends.first().map(|e| e.1.saturating_duration_since(s.at)))
            .collect();
        (one, round)
    }
}

fn pairs(got: &[Got]) -> Vec<(String, u64)> {
    got.iter().map(|g| (g.id.clone(), g.hash)).collect()
}

/// `streams` senders, each to its own recipient, together `rate` mails a second for `run`.
fn traffic(
    link: &PeerLink,
    to: PeerId,
    book: &Book,
    tag: &str,
    streams: u64,
    rate: f64,
    run: Duration,
    max: usize,
) -> Vec<tokio::task::JoinHandle<()>> {
    (0..streams)
        .map(|n| {
            let (link, book, tag) = (link.clone(), book.clone(), tag.to_string());
            tokio::spawn(async move {
                let mut rng = Rng::new(seed() ^ hash(&tag) ^ n);
                let mut tick =
                    tokio::time::interval(Duration::from_secs_f64(streams as f64 / rate));
                tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
                let until = Instant::now() + run;
                let mut seq = 0;
                while Instant::now() < until {
                    tick.tick().await;
                    seq += 1;
                    let len = rng.size(max);
                    let text = body(&mut rng, len);
                    book.send(
                        &link,
                        to,
                        &format!("{tag}-{n}-{seq}"),
                        seq,
                        &format!("{tag}r{n}"),
                        text,
                    );
                }
            })
        })
        .collect()
}

async fn join(all: Vec<tokio::task::JoinHandle<()>>) {
    for one in all {
        one.await.unwrap();
    }
}

// ── 1. sustained, link layer ──

/// Both ways at once; over a lossy, slow hop when `SOAK_LOSS` / `SOAK_DELAY_MS` / `SOAK_JITTER_MS` / `SOAK_RATE_KB` are set.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "soak"]
async fn sustained() {
    begin("sustained");
    let secs = knob("SOAK_SECS", 120);
    let rate = knob("SOAK_PER_SEC", 100) as f64;
    let max = knob("SOAK_MAX_BODY", 65_536) as usize;
    let a0 = new_pc().await;
    let hop = Hop::start(a0.addr).await;
    let hopped = std::env::var("SOAK_HOP").is_ok();
    let b0 = new_pc().await;
    a0.link.add(entry(b0.id, "bee", None)).unwrap();
    b0.link
        .add(entry(a0.id, "ay", Some(if hopped { hop.addr } else { a0.addr })))
        .unwrap();
    wait_online(&a0.link, &b0.id).await;
    wait_online(&b0.link, &a0.id).await;
    let (a, b) = (a0, b0);
    hop.loss.store(knob("SOAK_LOSS", 0), Ordering::Release);
    hop.delay_us
        .store(knob("SOAK_DELAY_MS", 0) * 1000, Ordering::Release);
    hop.jitter_us
        .store(knob("SOAK_JITTER_MS", 0) * 1000, Ordering::Release);
    hop.rate
        .store(knob("SOAK_RATE_KB", 0) * 1024, Ordering::Release);
    let key = lock(&a.link.core.book).chosen(&b.id);
    let start_mem = mem();
    let (ab, ba) = (Book::default(), Book::default());
    let run = Duration::from_secs(secs);
    let mut all = traffic(&a.link, b.id, &ab, "ab", 4, rate, run, max);
    all.extend(traffic(&b.link, a.id, &ba, "ba", 4, rate, run, max));
    let (mut mems, mut passed) = (Vec::new(), Vec::new());
    for _ in 0..(secs / 10).max(1) {
        tokio::time::sleep(Duration::from_secs(10.min(secs))).await;
        mems.push(mem().0);
        passed.push(hop.passed.load(Ordering::Acquire));
    }
    join(all).await;
    ab.settle(Duration::from_secs(130)).await;
    ba.settle(Duration::from_secs(130)).await;
    let same = lock(&a.link.core.book).chosen(&b.id) == key;
    let (gb, ga) = (
        std::mem::take(&mut *b.inbox.got.lock().unwrap()),
        std::mem::take(&mut *a.inbox.got.lock().unwrap()),
    );
    let (one_ab, rt_ab) = ab.latency(&gb);
    let (one_ba, rt_ba) = ba.latency(&ga);
    report(
        "1-sustained-link",
        json!({
            "secs": secs, "per_sec_each_way": rate, "max_body": max, "hop": hopped,
            "hop_loss_per_10k": hop.loss.load(Ordering::Acquire), "hop_delay_ms": knob("SOAK_DELAY_MS", 0), "hop_jitter_ms": knob("SOAK_JITTER_MS", 0),
            "hop_rate_kb": knob("SOAK_RATE_KB", 0),
            "hop_passed_every_10s": passed, "hop_passed": hop.passed.load(Ordering::Acquire), "hop_lost": hop.lost.load(Ordering::Acquire),
            "a_to_b": ab.check(&pairs(&gb)), "a_to_b_ends": ab.kinds(), "b_to_a": ba.check(&pairs(&ga)), "b_to_a_ends": ba.kinds(),
            "one_way_ms_ab": lat(one_ab), "one_way_ms_ba": lat(one_ba), "verdict_ms_ab": lat(rt_ab), "verdict_ms_ba": lat(rt_ba),
            "same_link_throughout": same, "mem_start": start_mem.0, "mem_every_10s": mems, "mem_peak": mem().1,
        }),
    );
    a.link.stop().await;
    b.link.stop().await;
}

/// Order alone: one sender, one recipient, mails handed to the link back to back (`wait` = the next only after the verdict).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "soak"]
async fn order() {
    begin("order");
    let (a, b) = new_pair(None).await;
    let mut out = serde_json::Map::new();
    for (name, gap_us, wait) in [
        ("back_to_back", 0u64, false),
        ("gap_1ms", 1_000, false),
        ("gap_20ms", 20_000, false),
        ("after_verdict", 0, true),
    ] {
        let book = Book::default();
        b.inbox.got.lock().unwrap().clear();
        let total = if gap_us >= 20_000 { 500 } else { 2_000u64 };
        for seq in 1..=total {
            let id = format!("{name}-{seq}");
            // Stay under the receiver's queue of 64.
            while book.open() >= 40 {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
            book.send(&a.link, b.id, &id, seq, "bob", format!("n{seq}"));
            if wait {
                while book.ended(&id).is_none() {
                    tokio::time::sleep(Duration::from_micros(200)).await;
                }
            } else if gap_us > 0 {
                tokio::time::sleep(Duration::from_micros(gap_us)).await;
            }
        }
        book.settle(PATIENCE).await;
        let got = pairs(&b.inbox.got.lock().unwrap());
        out.insert(name.into(), book.check(&got));
        out.insert(format!("{name}_ends"), book.kinds());
    }
    report("1-order", json!(out));
    a.link.stop().await;
    b.link.stop().await;
}

// ── 2. burst ──

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "soak"]
async fn burst() {
    begin("burst");
    let (a, b) = new_pair(None).await;
    let rounds = knob("SOAK_ROUNDS", 15);
    let (senders, each) = (8u64, knob("SOAK_EACH", 250));
    b.inbox.work_us.store(1_000, Ordering::Release);
    a.inbox.work_us.store(1_000, Ordering::Release);
    let key = lock(&a.link.core.book).chosen(&b.id);
    let before = mem().0;
    let (mut mems, mut quiet_ms, mut settle_ms) = (Vec::new(), Vec::new(), Vec::new());
    let (ab, ba) = (Book::default(), Book::default());
    for round in 0..rounds {
        let mut tasks = Vec::new();
        for (link, to, book, tag) in [
            (&a.link, b.id, &ab, "ab"),
            (&b.link, a.id, &ba, "ba"),
        ] {
            for n in 0..senders {
                let (link, book) = (link.clone(), book.clone());
                tasks.push(tokio::spawn(async move {
                    let mut rng = Rng::new(seed() ^ (round << 8) ^ n);
                    for i in 0..each {
                        let len = rng.size(65_536);
                        let text = body(&mut rng, len);
                        let seq = round * each + i + 1;
                        book.send(
                            &link,
                            to,
                            &format!("{tag}-{round}-{n}-{i}"),
                            seq,
                            &format!("r{n}"),
                            text,
                        );
                    }
                }));
            }
        }
        let t = Instant::now();
        join(tasks).await;
        ab.settle(Duration::from_secs(130)).await;
        ba.settle(Duration::from_secs(130)).await;
        settle_ms.push(t.elapsed().as_millis() as u64);
        // `SOAK_FORGET=1`: drop this test's own notes each round, so memory shows the link alone (the totals then cover the last round).
        if knob("SOAK_FORGET", 0) == 1 && round + 1 < rounds {
            for (book, inbox) in [(&ab, &b.inbox), (&ba, &a.inbox)] {
                let got: Vec<(String, u64)> = pairs(&inbox.got.lock().unwrap())
                    .into_iter()
                    .filter(|(id, _)| !id.starts_with("q-"))
                    .collect();
                println!("round {round}: {} {}", book.check(&got), book.kinds());
                *book.0.lock().unwrap() = HashMap::new();
                *inbox.got.lock().unwrap() = Vec::new();
            }
        }
        // Normal mail right after.
        let quiet = Book::default();
        quiet.send(&a.link, b.id, &format!("q-{round}"), 1, "quiet", "hi".into());
        quiet.settle(PATIENCE).await;
        let sent = quiet.0.lock().unwrap();
        let one = sent.values().next().unwrap();
        assert_eq!(one.ends[0].0, "delivered", "round {round}");
        quiet_ms.push((one.ends[0].1 - one.at).as_secs_f64() * 1e3);
        drop(sent);
        mems.push(mem().0);
    }
    tokio::time::sleep(Duration::from_secs(5)).await;
    let strip = |got: &[Got]| -> Vec<(String, u64)> {
        pairs(got)
            .into_iter()
            .filter(|(id, _)| !id.starts_with("q-"))
            .collect()
    };
    let (gb, ga) = (
        strip(&b.inbox.got.lock().unwrap()),
        strip(&a.inbox.got.lock().unwrap()),
    );
    report(
        "2-burst",
        json!({
            "rounds": rounds, "senders_each_way": senders, "mails_per_sender_and_round": each,
            "a_to_b": ab.check(&gb), "a_to_b_ends": ab.kinds(), "b_to_a": ba.check(&ga), "b_to_a_ends": ba.kinds(),
            "same_link_throughout": lock(&a.link.core.book).chosen(&b.id) == key,
            "round_settled_ms": settle_ms, "normal_mail_after_ms": quiet_ms,
            "mem_before": before, "mem_after_each": mems, "mem_5s_later": mem().0, "mem_peak": mem().1,
        }),
    );
    a.link.stop().await;
    b.link.stop().await;
}

// ── 4. disruption: the other PC is a real second process ──

fn hex(id: &PeerId) -> String {
    id.as_bytes().iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> PeerId {
    let mut out = [0u8; 32];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(&text[2 * i..2 * i + 2], 16).unwrap();
    }
    PeerId::from_bytes(out)
}

/// The second PC — run by [`disruption`] as its own process, never alone. Its folder and identity stay from run to run.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "soak child"]
async fn child() {
    let Ok(dir) = std::env::var("SOAK_CHILD_DIR") else {
        return;
    };
    begin("child");
    let dir = PathBuf::from(dir);
    let port = knob("SOAK_CHILD_PORT", 0) as u16;
    let a_addr: SocketAddr = std::env::var("SOAK_A_ADDR").unwrap().parse().unwrap();
    let run = std::env::var("SOAK_RUN").unwrap();
    let log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("events.log"))
        .unwrap();
    let say = StdMutex::new(log.try_clone().unwrap());
    let say = Arc::new(move |line: String| {
        let _ = say.lock().unwrap().write_all(format!("{line}\n").as_bytes());
    });
    let inbox = Arc::new(Recorder {
        log: Some(StdMutex::new(log)),
        ..Recorder::default()
    });
    let link = start_test_link(
        &dir,
        &Locks::default(),
        &Arc::default(),
        Some(Host {
            mail: inbox.clone(),
            bell: DirectoryBell::new(),
        }),
    )
    .await;
    if link.snapshot().network.as_ref().map(|n| n.enabled) != Some(true) {
        link.set_network(quiet(port)).unwrap();
    }
    let id = link.ensure_identity().unwrap();
    say(format!("ID {} {run}", hex(&id)));
    if let Ok(a_id) = std::env::var("SOAK_A_ID") {
        let a_id = unhex(&a_id);
        if link.snapshot().peers.is_empty() {
            link.add(entry(a_id, "ay", Some(a_addr))).unwrap();
        }
        let (sender, tell) = (link.clone(), say.clone());
        tokio::spawn(async move {
            let mut rng = Rng::new(seed() ^ hash(&run));
            for seq in 1u64.. {
                let len = rng.size(16_384);
                let text = body(&mut rng, len);
                let id = format!("c{run}-{seq}");
                tell(format!("S {id} {}", hash(&text)));
                let (tell, key) = (tell.clone(), id.clone());
                sender.send_mail(
                    a_id,
                    mail(&id, &format!("r{}", seq % 4), text),
                    Box::new(move |end| tell(format!("E {key} {}", kind(&end)))),
                );
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
        });
    }
    // "stop" on stdin (or its end) = a graceful stop.
    tokio::task::spawn_blocking(|| {
        let mut line = String::new();
        let _ = std::io::stdin().read_line(&mut line);
    })
    .await
    .unwrap();
    link.stop().await;
    say(format!("STOPPED {}", std::process::id()));
    std::process::exit(0);
}

fn spawn_child(
    dir: &Path,
    port: u16,
    a: (&PeerId, SocketAddr),
    run: &str,
    paired: bool,
) -> std::process::Child {
    let mut cmd = std::process::Command::new(std::env::current_exe().unwrap());
    cmd.args([
        "link::peer::runtime::tests::soak::child",
        "--exact",
        "--ignored",
        "--nocapture",
    ])
    .env("SOAK_CHILD_DIR", dir)
    .env("SOAK_CHILD_PORT", port.to_string())
    .env("SOAK_A_ADDR", a.1.to_string())
    .env("SOAK_RUN", run)
    .stdin(std::process::Stdio::piped())
    .stdout(std::process::Stdio::null());
    if paired {
        cmd.env("SOAK_A_ID", hex(a.0));
    }
    cmd.spawn().unwrap()
}

/// `SOAK_CYCLES` cycles: half end the other PC's process at once (kill), half stop it as the daemon does; the same folder starts again.
///   `SOAK_BOTH_DIAL=1`: A knows the child's address too.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "soak"]
async fn disruption() {
    begin("disruption");
    let cycles = knob("SOAK_CYCLES", 26);
    let both = knob("SOAK_BOTH_DIAL", 0) == 1;
    let mut rng = Rng::new(seed());
    let a = new_pc().await;
    let dir = TempDir::new();
    let port = free_port();
    let events = dir.path().join("events.log");
    let read_events = || std::fs::read_to_string(&events).unwrap_or_default();
    // First run only makes the identity.
    let mut child = spawn_child(dir.path(), port, (&a.id, a.addr), "0", false);
    let until = Instant::now() + PATIENCE;
    while !read_events().contains("ID ") {
        assert!(Instant::now() < until, "the child did not start");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    child.stdin.take().unwrap().write_all(b"stop\n").unwrap();
    child.wait().unwrap();
    let b_id = unhex(read_events().split_whitespace().nth(1).unwrap());
    let b_addr = SocketAddr::from(([127, 0, 0, 1], port));
    a.link
        .add(entry(b_id, "bee", both.then_some(b_addr)))
        .unwrap();

    let ab = Book::default();
    let stop = Arc::new(AtomicBool::new(false));
    let sender = {
        let (link, book, stop) = (a.link.clone(), ab.clone(), stop.clone());
        tokio::spawn(async move {
            let mut rng = Rng::new(seed() ^ 77);
            let mut seq = 0;
            while !stop.load(Ordering::Acquire) {
                seq += 1;
                let len = rng.size(16_384);
                let text = body(&mut rng, len);
                book.send(
                    &link,
                    b_id,
                    &format!("a-{seq}"),
                    seq,
                    &format!("r{}", seq % 4),
                    text,
                );
                tokio::time::sleep(Duration::from_millis(knob("SOAK_EVERY_MS", 100))).await;
            }
        })
    };
    // The first mail sent after `from` that was delivered.
    let delivered_after = |from: Instant| {
        ab.0.lock()
            .unwrap()
            .values()
            .filter(|s| s.at >= from)
            .filter_map(|s| s.ends.first().filter(|e| e.0 == "delivered").map(|e| e.1))
            .min()
    };
    let mut child = spawn_child(dir.path(), port, (&a.id, a.addr), "1", true);
    let mut rows = Vec::new();
    let (mut up_kill, mut up_stop, mut notice_kill, mut notice_stop) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let mut never = 0;
    let t0 = Instant::now();
    let mut from = t0;
    for cycle in 1..=cycles + 1 {
        let mut up = None;
        while from.elapsed() < Duration::from_secs(120) {
            up = delivered_after(from);
            if up.is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let killed_before = cycle > 1 && cycle % 2 == 0;
        match up {
            Some(at) if cycle > 1 => {
                let took = at - from;
                rows.push(json!([if killed_before { "kill" } else { "stop" }, took.as_millis() as u64]));
                if killed_before { &mut up_kill } else { &mut up_stop }.push(took);
            }
            Some(_) => {}
            None => {
                never += 1;
                println!("cycle {cycle}: no delivered mail within 120 s; A shows {:?}", online_of(&a.link.snapshot(), &b_id));
            }
        }
        if cycle > cycles {
            break;
        }
        tokio::time::sleep(Duration::from_millis(500 + rng.below(1500))).await;
        let kill = cycle % 2 == 1;
        let down = Instant::now();
        if kill {
            child.kill().unwrap();
        } else {
            child.stdin.take().unwrap().write_all(b"stop\n").unwrap();
        }
        child.wait().unwrap();
        // How long a stop takes, or how fast a dead PC's port refuses — then off for up to 3 s.
        if kill { &mut notice_kill } else { &mut notice_stop }.push(down.elapsed());
        tokio::time::sleep(Duration::from_millis(rng.below(3000))).await;
        from = Instant::now();
        child = spawn_child(dir.path(), port, (&a.id, a.addr), &(cycle + 1).to_string(), true);
    }
    stop.store(true, Ordering::Release);
    sender.await.unwrap();
    ab.settle(Duration::from_secs(135)).await;
    child.stdin.take().unwrap().write_all(b"stop\n").unwrap();
    child.wait().unwrap();

    let text = read_events();
    let mut arrived_b = Vec::new();
    let (mut c_sent, mut c_ends): (HashMap<String, u64>, HashMap<String, Vec<String>>) =
        Default::default();
    for line in text.lines() {
        let mut w = line.split(' ');
        match (w.next(), w.next(), w.next()) {
            (Some("R"), Some(id), Some(h)) => arrived_b.push((id.to_string(), h.parse().unwrap())),
            (Some("S"), Some(id), Some(h)) => {
                c_sent.insert(id.to_string(), h.parse().unwrap());
            }
            (Some("E"), Some(id), Some(k)) => {
                c_ends.entry(id.to_string()).or_default().push(k.to_string())
            }
            _ => {}
        }
    }
    let mut arrived_a: HashMap<String, (u32, u64)> = HashMap::new();
    for g in a.inbox.got.lock().unwrap().iter() {
        arrived_a.entry(g.id.clone()).or_insert((0, g.hash)).0 += 1;
    }
    let (mut lost, mut phantom, mut dup, mut changed) = (0, 0, 0, 0);
    let mut c_kinds: std::collections::BTreeMap<String, u64> = Default::default();
    for (id, h) in &c_sent {
        let (n, got_h) = arrived_a.get(id).copied().unwrap_or((0, *h));
        dup += u64::from(n > 1);
        changed += u64::from(got_h != *h);
        let end = c_ends.get(id).and_then(|e| e.first());
        *c_kinds
            .entry(end.cloned().unwrap_or("sender ended first".into()))
            .or_default() += 1;
        match end.map(String::as_str) {
            Some("delivered") => lost += u64::from(n == 0),
            Some("unconfirmed") | None => {}
            Some(_) => phantom += u64::from(n > 0),
        }
    }
    let waited: Vec<Duration> = ab
        .0
        .lock()
        .unwrap()
        .values()
        .filter_map(|s| s.ends.first().filter(|e| e.0 == "unconfirmed").map(|e| e.1 - s.at))
        .collect();
    let row = row_of(&a.link, &b_id);
    report(
        "4-disruption",
        json!({
            "cycles": cycles, "a_dials_too": both, "secs": t0.elapsed().as_secs(), "never_back_in_120s": never,
            "relink_ms_after_kill": lat(up_kill), "relink_ms_after_stop": lat(up_stop), "relink_each": rows,
            "exit_ms_kill": lat(notice_kill), "exit_ms_stop": lat(notice_stop),
            "a_to_b": ab.check(&arrived_b), "a_to_b_ends": ab.kinds(), "unconfirmed_known_after_ms": lat(waited),
            "b_to_a": {"sent": c_sent.len(), "ends": c_kinds, "said_delivered_but_lost": lost, "said_not_sent_but_arrived": phantom, "duplicated": dup, "body_changed": changed},
            "a_warning_on_b": format!("{:?}", row.warning), "a_live_links_now": live_links(&a.link, &b_id), "mem": mem().0,
        }),
    );
    a.link.stop().await;
}

fn row_of(link: &PeerLink, id: &PeerId) -> PeerRow {
    link.rows().into_iter().find(|r| r.peer.id == *id).unwrap()
}

#[cfg(windows)]
#[link(name = "ntdll")]
extern "system" {
    fn NtSuspendProcess(process: *mut std::ffi::c_void) -> i32;
    fn NtResumeProcess(process: *mut std::ffi::c_void) -> i32;
}

fn freeze(child: &std::process::Child, on: bool) {
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle as _;
        let handle = child.as_raw_handle();
        let status = unsafe {
            if on {
                NtSuspendProcess(handle.cast())
            } else {
                NtResumeProcess(handle.cast())
            }
        };
        assert_eq!(status, 0);
    }
    #[cfg(not(windows))]
    let _ = (child, on);
}

/// The other PC's whole process stands still for a while (a PC asleep) and goes on.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "soak"]
async fn frozen() {
    begin("frozen");
    let both = knob("SOAK_BOTH_DIAL", 1) == 1;
    let naps: Vec<u64> = std::env::var("SOAK_NAPS")
        .unwrap_or("5,20,27,35,45,90,35,35".into())
        .split(',')
        .map(|s| s.parse().unwrap())
        .collect();
    let a = new_pc().await;
    let dir = TempDir::new();
    let port = free_port();
    let events = dir.path().join("events.log");
    let read_events = || std::fs::read_to_string(&events).unwrap_or_default();
    let mut child = spawn_child(dir.path(), port, (&a.id, a.addr), "0", false);
    let until = Instant::now() + PATIENCE;
    while !read_events().contains("ID ") {
        assert!(Instant::now() < until, "the child did not start");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    child.stdin.take().unwrap().write_all(b"stop\n").unwrap();
    child.wait().unwrap();
    let b_id = unhex(read_events().split_whitespace().nth(1).unwrap());
    let b_addr = SocketAddr::from(([127, 0, 0, 1], port));
    a.link
        .add(entry(b_id, "bee", both.then_some(b_addr)))
        .unwrap();
    let mut child = spawn_child(dir.path(), port, (&a.id, a.addr), "1", true);
    wait_online(&a.link, &b_id).await;
    let ab = Book::default();
    let stop = Arc::new(AtomicBool::new(false));
    let sender = {
        let (link, book, stop) = (a.link.clone(), ab.clone(), stop.clone());
        tokio::spawn(async move {
            let mut rng = Rng::new(seed() ^ 78);
            let mut seq = 0;
            while !stop.load(Ordering::Acquire) {
                seq += 1;
                let len = rng.size(8_192);
                let text = body(&mut rng, len);
                book.send(&link, b_id, &format!("a-{seq}"), seq, &format!("r{}", seq % 4), text);
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
        })
    };
    let mut rows = Vec::new();
    for nap in naps {
        tokio::time::sleep(Duration::from_secs(3)).await;
        freeze(&child, true);
        let t = Instant::now();
        let mut saw = None;
        while t.elapsed() < Duration::from_secs(nap) {
            if saw.is_none() && online_of(&a.link.snapshot(), &b_id) != Some(Online::Online) {
                saw = Some(t.elapsed().as_millis() as u64);
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        freeze(&child, false);
        let back = Instant::now();
        let n_a = a.inbox.n();
        let (mut a_to_b, mut b_to_a) = (None, None);
        while (a_to_b.is_none() || b_to_a.is_none()) && back.elapsed() < Duration::from_secs(150) {
            if a_to_b.is_none() {
                a_to_b = ab
                    .0
                    .lock()
                    .unwrap()
                    .values()
                    .filter(|s| s.at >= back)
                    .filter_map(|s| s.ends.first().filter(|e| e.0 == "delivered").map(|e| e.1))
                    .min()
                    .map(|at| (at - back).as_millis() as u64);
            }
            if b_to_a.is_none() && a.inbox.n() > n_a {
                b_to_a = Some(back.elapsed().as_millis() as u64);
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        rows.push(json!({"asleep_s": nap, "a_showed_offline_ms": saw, "a_to_b_again_ms": a_to_b, "b_to_a_again_ms": b_to_a, "a_warning": format!("{:?}", row_of(&a.link, &b_id).warning)}));
        println!("nap {}", rows.last().unwrap());
    }
    stop.store(true, Ordering::Release);
    sender.await.unwrap();
    ab.settle(Duration::from_secs(135)).await;
    child.stdin.take().unwrap().write_all(b"stop\n").unwrap();
    child.wait().unwrap();
    let text = read_events();
    let mut arrived_b = Vec::new();
    let mut c_ends: std::collections::BTreeMap<String, u64> = Default::default();
    for line in text.lines() {
        let mut w = line.split(' ');
        match (w.next(), w.next(), w.next()) {
            (Some("R"), Some(id), Some(h)) => arrived_b.push((id.to_string(), h.parse().unwrap())),
            (Some("E"), Some(_), Some(k)) => *c_ends.entry(k.to_string()).or_default() += 1,
            _ => {}
        }
    }
    let mut seen = HashSet::new();
    let dup_a = a.inbox.got.lock().unwrap().iter().filter(|g| !seen.insert(g.id.clone())).count();
    report(
        "4-frozen",
        json!({"a_dials_too": both, "naps": rows, "a_to_b": ab.check(&arrived_b), "a_to_b_ends": ab.kinds(), "b_to_a_ends": c_ends, "b_to_a_duplicated": dup_a}),
    );
    a.link.stop().await;
}

/// The line between two running PCs goes dead (a cable pulled, sleep) for a while and comes back.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "soak"]
async fn blackout() {
    begin("blackout");
    let a = new_pc().await;
    let hop = Hop::start(a.addr).await;
    let b = new_pc().await;
    a.link.add(entry(b.id, "bee", None)).unwrap();
    b.link.add(entry(a.id, "ay", Some(hop.addr))).unwrap();
    wait_online(&a.link, &b.id).await;
    wait_online(&b.link, &a.id).await;
    let (ab, ba) = (Book::default(), Book::default());
    let mut rows = Vec::new();
    let outages: Vec<u64> = std::env::var("SOAK_OUTAGES")
        .unwrap_or("3,10,20,40,60,40".into())
        .split(',')
        .map(|s| s.parse().unwrap())
        .collect();
    let stop = Arc::new(AtomicBool::new(false));
    let mut senders = Vec::new();
    for (link, to, book, tag) in [(&a.link, b.id, &ab, "ab"), (&b.link, a.id, &ba, "ba")] {
        let (link, book, stop) = (link.clone(), book.clone(), stop.clone());
        senders.push(tokio::spawn(async move {
            let mut rng = Rng::new(seed() ^ hash(tag));
            let mut seq = 0;
            while !stop.load(Ordering::Acquire) {
                seq += 1;
                let len = rng.size(8_192);
                let text = body(&mut rng, len);
                book.send(&link, to, &format!("{tag}-{seq}"), seq, &format!("r{}", seq % 4), text);
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }));
    }
    tokio::time::sleep(Duration::from_secs(3)).await;
    let mut bypass = false;
    for secs in outages {
        let key = lock(&a.link.core.book).chosen(&b.id);
        let arrived = b.inbox.n();
        hop.cut.store(true, Ordering::Release);
        let cut = Instant::now();
        let (mut a_saw, mut b_saw) = (None, None);
        tokio::time::sleep(Duration::from_millis(500)).await;
        let settled = b.inbox.n();
        while cut.elapsed() < Duration::from_secs(secs) {
            tokio::time::sleep(Duration::from_millis(50)).await;
            if a_saw.is_none() && online_of(&a.link.snapshot(), &b.id) != Some(Online::Online) {
                a_saw = Some(cut.elapsed().as_millis() as u64);
            }
            if b_saw.is_none() && online_of(&b.link.snapshot(), &a.id) != Some(Online::Online) {
                b_saw = Some(cut.elapsed().as_millis() as u64);
            }
        }
        bypass |= b.inbox.n() > settled + 2;
        let during = b.inbox.n() - settled;
        hop.cut.store(false, Ordering::Release);
        let back = Instant::now();
        let first = loop {
            let found = {
                let sent = ab.0.lock().unwrap();
                sent.values()
                    .filter(|s| s.at >= back)
                    .filter_map(|s| s.ends.first().filter(|e| e.0 == "delivered").map(|e| e.1))
                    .min()
            };
            if let Some(at) = found {
                break Some((at - back).as_millis() as u64);
            }
            if back.elapsed() > Duration::from_secs(150) {
                break None;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        };
        let _ = arrived;
        rows.push(json!({
            "outage_s": secs, "a_showed_offline_ms": a_saw, "b_showed_offline_ms": b_saw, "arrived_during": during,
            "first_new_mail_delivered_ms_after": first, "same_link": lock(&a.link.core.book).chosen(&b.id) == key,
        }));
        println!("outage {}", rows.last().unwrap());
        tokio::time::sleep(Duration::from_secs(3)).await;
    }
    stop.store(true, Ordering::Release);
    join(senders).await;
    ab.settle(Duration::from_secs(135)).await;
    ba.settle(Duration::from_secs(135)).await;
    let (gb, ga) = (
        pairs(&b.inbox.got.lock().unwrap()),
        pairs(&a.inbox.got.lock().unwrap()),
    );
    let slow: Vec<Duration> = ab
        .0
        .lock()
        .unwrap()
        .values()
        .filter_map(|s| s.ends.first().filter(|e| e.0 == "delivered").map(|e| e.1 - s.at))
        .collect();
    report(
        "4-blackout",
        json!({
            "outages": rows, "went_around_the_hop": bypass,
            "a_to_b": ab.check(&gb), "a_to_b_ends": ab.kinds(), "b_to_a": ba.check(&ga), "b_to_a_ends": ba.kinds(),
            "delivered_verdict_ms": lat(slow),
            "a_warning": format!("{:?}", row_of(&a.link, &b.id).warning), "b_warning": format!("{:?}", row_of(&b.link, &a.id).warning),
        }),
    );
    a.link.stop().await;
    b.link.stop().await;
}

// ── 5. removal under traffic ──

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "soak"]
async fn removal() {
    begin("removal");
    let rounds = knob("SOAK_ROUNDS", 20);
    let (a, b) = new_pair(None).await;
    a.inbox.work_us.store(2_000, Ordering::Release);
    let ba = Book::default();
    let stop = Arc::new(AtomicBool::new(false));
    let mut senders = Vec::new();
    for n in 0..4u64 {
        let (link, to, book, stop) = (b.link.clone(), a.id, ba.clone(), stop.clone());
        senders.push(tokio::spawn(async move {
            let mut rng = Rng::new(seed() ^ n);
            let mut seq = 0;
            while !stop.load(Ordering::Acquire) {
                seq += 1;
                let len = rng.size(16_384);
                let text = body(&mut rng, len);
                book.send(&link, to, &format!("b-{n}-{seq}"), seq, &format!("r{n}"), text);
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }));
    }
    let (mut gone_a, mut gone_b, mut call, mut late_by) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let (mut after, mut refused, mut knocked, mut back) = (0usize, 0, 0, Vec::new());
    for round in 0..rounds {
        tokio::time::sleep(Duration::from_millis(1_000)).await;
        let t = Instant::now();
        let link = a.link.clone();
        let b_id = b.id;
        tokio::task::spawn_blocking(move || link.remove(&b_id).map(|r| r.saved.is_ok()))
            .await
            .unwrap()
            .unwrap();
        let removed = Instant::now();
        call.push(removed - t);
        while live_links(&a.link, &b.id) > 0 {
            assert!(t.elapsed() < Duration::from_secs(10), "round {round}: still linked");
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        gone_a.push(t.elapsed());
        while online_of(&b.link.snapshot(), &a.id) == Some(Online::Online) {
            assert!(t.elapsed() < Duration::from_secs(10), "round {round}: B still online");
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        gone_b.push(t.elapsed());
        // B's own redial comes 2 s on; wait for its refusal.
        let until = Instant::now() + Duration::from_secs(6);
        let mut seen = false;
        while Instant::now() < until && !seen {
            seen = online_of(&b.link.snapshot(), &a.id) == Some(Online::Refused);
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        refused += u32::from(seen);
        knocked += u32::from(a.link.snapshot().knocks.iter().any(|k| k.id == b.id));
        // Anything of B's that reached A's mail host after `remove` returned.
        for g in a.inbox.got.lock().unwrap().iter().filter(|g| g.at > removed) {
            after += 1;
            late_by.push(g.at - removed);
        }
        a.inbox.got.lock().unwrap().retain(|g| g.at <= removed);
        let t = Instant::now();
        a.link.add(entry(b.id, "bee", None)).unwrap();
        let _ = tokio::task::spawn_blocking({
            let (link, id) = (b.link.clone(), a.id);
            move || link.redial(&id)
        })
        .await
        .unwrap();
        wait_online(&a.link, &b.id).await;
        wait_online(&b.link, &a.id).await;
        back.push(t.elapsed());
    }
    stop.store(true, Ordering::Release);
    join(senders).await;
    ba.settle(Duration::from_secs(130)).await;
    let got = pairs(&a.inbox.got.lock().unwrap());
    report(
        "5-removal",
        json!({
            "rounds": rounds, "remove_call_ms": lat(call), "a_link_gone_ms": lat(gone_a), "b_sees_gone_ms": lat(gone_b),
            "mails_processed_after_remove_returned": after, "latest_after_ms": lat(late_by),
            "rounds_later_attempt_refused": refused, "rounds_knock_listed": knocked, "relink_after_add_and_redial_ms": lat(back),
            "b_to_a": ba.check(&got), "b_to_a_ends": ba.kinds(),
        }),
    );
    a.link.stop().await;
    b.link.stop().await;
}

// ── a PC that writes its own frames ──

struct Rogue {
    endpoint: IrohEndpoint,
    key: [u8; 32],
    _listener: IrohListener,
}

type Ends = (Box<dyn LinkTx>, Box<dyn LinkRx>);

fn secret(n: u64) -> [u8; 32] {
    let mut rng = Rng::new(seed() ^ n.wrapping_mul(0x1234_5678_9ABC));
    let mut out = [0u8; 32];
    for chunk in out.chunks_mut(8) {
        chunk.copy_from_slice(&rng.next().to_le_bytes());
    }
    out
}

impl Rogue {
    async fn new(n: u64) -> Self {
        let key = secret(n);
        let (endpoint, listener) = IrohEndpoint::bind(
            IrohConfig {
                secret_key: key,
                alpn: ALPN.to_vec(),
                listen_port: 0,
                loopback_only: true,
                relay: adapter::Helper::Disabled,
                address_lookup: adapter::Helper::Disabled,
                lan: None,
                max_payload: MAX_FRAME_BYTES,
            },
            IrohAcceptPolicy {
                accept_if: Arc::new(|_| true),
                handshake_timeout: PATIENCE,
                stream_accept_timeout: PATIENCE,
                max_pending: 4,
            },
            Arc::new(engram_dashboard_transport::SystemClock),
        )
        .await
        .unwrap();
        Self {
            endpoint,
            key,
            _listener: listener,
        }
    }
    fn id(&self) -> PeerId {
        PeerId::from_bytes(public_key(&self.key))
    }
    async fn dial(&self, to: &Pc) -> Result<Ends, String> {
        let address = dial_address(to.id.as_bytes(), &[to.addr]);
        match tokio::time::timeout(PATIENCE, self.endpoint.dialer().dial(&address)).await {
            Ok(Ok(ends)) => Ok(ends),
            Ok(Err(e)) => Err(format!("{e}")),
            Err(_) => Err("dial timeout".into()),
        }
    }
    /// Dials and shakes hands as a listed PC does.
    async fn linked(&self, to: &Pc) -> Ends {
        let (mut tx, mut rx) = self.dial(to).await.unwrap();
        tx.send(hello(seed() ^ self.key[0] as u64)).await.unwrap();
        let first = tokio::time::timeout(PATIENCE, rx.recv()).await.unwrap();
        assert!(matches!(first, Ok(LinkRead::Frame(Frame::Text(_)))), "{first:?}");
        (tx, rx)
    }
}

fn hello(run: u64) -> Frame {
    frame_of(&PeerMsg::Hello {
        protocol_version: PEER_WIRE_VERSION,
        instance: Instance::from_u128(u128::from(run) << 32 | 7),
    })
}

/// Reads until the verdict of `id`, or how the link ended.
async fn verdict(rx: &mut Box<dyn LinkRx>, id: &str, cap: Duration) -> Result<String, String> {
    let until = tokio::time::Instant::now() + cap;
    loop {
        match tokio::time::timeout_at(until, rx.recv()).await {
            Err(_) => return Err("no answer".into()),
            Ok(Ok(LinkRead::Frame(Frame::Text(text)))) => {
                if let Ok(PeerMsg::MailVerdict(v)) = serde_json::from_str::<PeerMsg>(&text) {
                    if v.id == id {
                        return Ok(kind(&MailEnd::Verdict(v.rows)));
                    }
                }
            }
            Ok(Ok(LinkRead::Frame(_))) => {}
            Ok(Ok(LinkRead::Closed(close))) => return Err(format!("closed: {close:?}")),
            Ok(Err(e)) => return Err(format!("link error: {e}")),
        }
    }
}

// ── 6. an unpaired third PC ──

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "soak"]
async fn unpaired() {
    begin("unpaired");
    let phase = Duration::from_secs(knob("SOAK_SECS", 40));
    let (a, b) = new_pair(None).await;
    let (ab, ba) = (Book::default(), Book::default());
    let mut lats = serde_json::Map::new();
    let measure = |name: &str, from: Instant, lats: &mut serde_json::Map<String, serde_json::Value>| {
        for (dir, book) in [("ab", &ab), ("ba", &ba)] {
            let rt: Vec<Duration> = book
                .0
                .lock()
                .unwrap()
                .values()
                .filter(|s| s.at >= from)
                .filter_map(|s| s.ends.first().map(|e| e.1 - s.at))
                .collect();
            lats.insert(format!("{name}_{dir}_verdict_ms"), lat(rt));
        }
    };
    let run = |n: u64| {
        let mut all = traffic(&a.link, b.id, &ab, &format!("ab{n}"), 4, 40.0, phase, 16_384);
        all.extend(traffic(&b.link, a.id, &ba, &format!("ba{n}"), 4, 40.0, phase, 16_384));
        all
    };
    let mem0 = mem().0;
    let from = Instant::now();
    join(run(0)).await;
    ab.settle(PATIENCE).await;
    ba.settle(PATIENCE).await;
    measure("before", from, &mut lats);

    // The strangers run on threads of their own: 2 loops on one key each, 2 loops over 50 keys each, and a real third PC.
    let stop = Arc::new(AtomicBool::new(false));
    let tally = Arc::new(StdMutex::new(std::collections::BTreeMap::<String, u64>::new()));
    let ids = Arc::new(StdMutex::new(HashSet::new()));
    let target = (a.id, a.addr);
    let from = Instant::now();
    let mut threads = Vec::new();
    for t in 0..4u64 {
        let (stop, tally, ids) = (stop.clone(), tally.clone(), ids.clone());
        threads.push(std::thread::spawn(move || {
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(1)
                .enable_all()
                .build()
                .unwrap()
                .block_on(async move {
                    let mut keys = Vec::new();
                    for k in 0..if t < 2 { 1 } else { 50 } {
                        let rogue = Rogue::new(1_000 * (t + 1) + k).await;
                        ids.lock().unwrap().insert(rogue.id());
                        keys.push(rogue);
                    }
                    let address = dial_address(target.0.as_bytes(), &[target.1]);
                    let mut n = 0;
                    while !stop.load(Ordering::Acquire) {
                        let rogue = &keys[n % keys.len()];
                        n += 1;
                        let dialed = tokio::time::timeout(
                            Duration::from_secs(10),
                            rogue.endpoint.dialer().dial(&address),
                        )
                        .await;
                        let what = match dialed {
                            Err(_) => "dial timeout".to_string(),
                            Ok(Err(e)) => format!("dial: {e}"),
                            Ok(Ok((mut tx, mut rx))) => {
                                // Before the refusal is read: a Hello and a mail at once.
                                let _ = tx.send(hello(n as u64)).await;
                                let _ = tx
                                    .send(frame_of(&PeerMsg::Mail(mail("m-stranger", "bob", "in".into()))))
                                    .await;
                                match verdict(&mut rx, "m-stranger", Duration::from_secs(10)).await {
                                    Ok(v) => format!("GOT A VERDICT {v}"),
                                    Err(e) => e,
                                }
                            }
                        };
                        *tally.lock().unwrap().entry(what).or_default() += 1;
                    }
                });
        }));
    }
    let c = new_pc().await;
    c.link.add(entry(a.id, "ay", Some(a.addr))).unwrap();
    let cc = Book::default();
    let c_task = {
        let (link, to, book, stop) = (c.link.clone(), a.id, cc.clone(), stop.clone());
        tokio::spawn(async move {
            let mut n = 0u64;
            while !stop.load(Ordering::Acquire) {
                n += 1;
                book.send(&link, to, &format!("c-{n}"), n, "bob", "from c".into());
                let link = link.clone();
                let _ = tokio::task::spawn_blocking(move || link.redial(&to)).await;
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
        })
    };
    let traffic_on = run(1);
    let mut worst_knocks = 0;
    let mut mems = Vec::new();
    let mut changes = a.link.changes();
    let mut rings = 0u64;
    let until = Instant::now() + phase;
    while Instant::now() < until {
        if tokio::time::timeout(Duration::from_millis(100), changes.changed())
            .await
            .is_ok()
        {
            rings += 1;
        }
        worst_knocks = worst_knocks.max(a.link.snapshot().knocks.len());
        if mems.len() < (from.elapsed().as_secs() / 10) as usize {
            mems.push(mem().0);
        }
    }
    join(traffic_on).await;
    ab.settle(PATIENCE).await;
    ba.settle(PATIENCE).await;
    measure("during", from, &mut lats);
    let c_state = online_of(&c.link.snapshot(), &a.id);
    stop.store(true, Ordering::Release);
    c_task.await.unwrap();
    tokio::task::spawn_blocking(move || threads.into_iter().for_each(|t| t.join().unwrap()))
        .await
        .unwrap();
    let from = Instant::now();
    join(run(2)).await;
    ab.settle(PATIENCE).await;
    ba.settle(PATIENCE).await;
    measure("after", from, &mut lats);
    let strangers = a
        .inbox
        .got
        .lock()
        .unwrap()
        .iter()
        .filter(|g| g.from != b.id)
        .count();
    let snapshot = a.link.snapshot();
    report(
        "6-unpaired",
        json!({
            "phase_s": phase.as_secs(), "attempts": *tally.lock().unwrap(), "stranger_keys": ids.lock().unwrap().len() + 1,
            "stranger_mails_processed": strangers, "real_third_pc_state": format!("{c_state:?}"), "real_third_pc_mails": cc.kinds(),
            "knock_rows_max": worst_knocks, "knock_rows_cap": MAX_KNOCKS, "knocks_counted_in_rows": snapshot.knocks.iter().map(|k| k.count).sum::<u64>(),
            "change_rings_during": rings, "latency": lats,
            "a_to_b": ab.check(&pairs(&b.inbox.got.lock().unwrap())), "a_to_b_ends": ab.kinds(),
            "b_to_a": ba.check(&pairs(&a.inbox.got.lock().unwrap())), "b_to_a_ends": ba.kinds(),
            "mem_before": mem0, "mem_during": mems, "mem_after": mem().0, "mem_peak": mem().1,
        }),
    );
    a.link.stop().await;
    b.link.stop().await;
    c.link.stop().await;
}

// ── 7. hostile input over a linked connection ──

fn raw_frame(kind: u8, len: u32, payload: &[u8]) -> Vec<u8> {
    let mut out = vec![kind];
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(payload);
    out
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "soak"]
async fn hostile() {
    begin("hostile");
    let (a, b) = new_pair(None).await;
    // The honest pair keeps talking all along.
    let ba = Book::default();
    let stop = Arc::new(AtomicBool::new(false));
    let honest = {
        let (link, to, book, stop) = (b.link.clone(), a.id, ba.clone(), stop.clone());
        tokio::spawn(async move {
            let mut n = 0u64;
            while !stop.load(Ordering::Acquire) {
                n += 1;
                book.send(&link, to, &format!("b-{n}"), n, "bob", format!("n{n}"));
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        })
    };
    let mut rng = Rng::new(seed());
    let garbage: String = (0..200_000).map(|_| (33 + rng.below(90)) as u8 as char).collect();
    let good = |id: &str| encode_text(&PeerMsg::Mail(mail(id, "bob", "x".into()))).unwrap();
    let text = |s: &str| vec![Frame::Text(s.to_string())];
    let many_rows = {
        let rows: Vec<String> = (0..150_000).map(|_| r#"{"tag":0,"to":""}"#.to_string()).collect();
        format!(r#"{{"type":"Mail","id":"m-x","from":{{"agent_id":"a","name":"n"}},"body":"","rows":[{}]}}"#, rows.join(","))
    };
    let verdict_rows = {
        let rows: Vec<String> = (0..80_000).map(|n| format!(r#"{{"tag":{n},"outcome":"delivered"}}"#)).collect();
        format!(r#"{{"type":"MailVerdict","id":"m-none","rows":[{}]}}"#, rows.join(","))
    };
    let dir = |rev, agents| {
        frame_of(&PeerMsg::DirSnapshot(DirSnapshot {
            run: Instance::from_u128(99),
            rev,
            agents,
        }))
    };
    let agents: Vec<DirAgent> = (0..30_000)
        .map(|n| DirAgent {
            id: format!("id-{n}"),
            name: format!("\u{202e}name{n}"),
            state: AgentState::Live,
        })
        .collect();
    let cases: Vec<(&str, Vec<Frame>)> = vec![
        ("empty text", text("")),
        ("200 KB of printable noise", text(&garbage)),
        ("cut JSON", text(&good("m-cut")[..40])),
        ("a mail cut before its last brace", text(good("m-cut2").trim_end_matches('}'))),
        ("unknown type", text(r#"{"type":"RunCommand","cmd":"calc"}"#)),
        ("wrong field types", text(r#"{"type":"Mail","id":7,"from":[],"rows":"x","body":null}"#)),
        ("tag out of range", text(r#"{"type":"Mail","id":"m-t","from":{"agent_id":"a","name":"n"},"rows":[{"tag":-1,"to":"bob"}],"body":"x"}"#)),
        ("lone surrogate in the body", text(r#"{"type":"Mail","id":"m-s","from":{"agent_id":"a","name":"n"},"rows":[{"tag":0,"to":"bob"}],"body":"\ud800"}"#)),
        ("100k nested arrays", text(&"[".repeat(100_000))),
        ("a mail with 150k rows", text(&many_rows)),
        ("a 3.9 MB body", text(&encode_text(&PeerMsg::Mail(mail("m-big", "bob", "x".repeat(3_900_000)))).unwrap())),
        ("a verdict nobody asked for, 80k rows", text(&verdict_rows)),
        ("binary frames", vec![Frame::Binary(vec![0xFF; 100_000]); 20]),
        ("keepalive frames", vec![Frame::Keepalive; 1_000]),
        ("Hello again, 1000 times", vec![hello(5); 1_000]),
        ("ProbeAck nobody asked for, 5000 times", vec![frame_of(&PeerMsg::ProbeAck { nonce: 1 }); 5_000]),
        ("Probe, 5000 times unread", vec![frame_of(&PeerMsg::Probe { nonce: 1 }); 5_000]),
        ("Duplicate warnings, 5000 times", vec![frame_of(&PeerMsg::Duplicate { kind: DuplicateKind::Duplicate }); 5_000]),
        ("DirResync, 5000 times", vec![frame_of(&PeerMsg::DirResync); 5_000]),
        ("ReplyOverdue, 5000 ids", (0..5_000).map(|n| frame_of(&PeerMsg::ReplyOverdue { request_id: format!("m-{n}") })).collect()),
        ("directory of another run, 30k rows", vec![dir(1, agents.clone()), dir(0, agents), dir(u64::MAX, Vec::new())]),
        ("directory deltas out of order", (0..1_000u64).rev().map(|rev| frame_of(&PeerMsg::DirDelta(DirDelta { run: Instance::from_u128(99), rev, upsert: vec![], remove: vec!["x".into()] }))).collect()),
        ("noise frames, 5000", (0..5_000).map(|n| Frame::Text(garbage[n..n + 40].to_string())).collect()),
    ];
    let mut rows = Vec::new();
    let mut accepted_bad = Vec::new();
    for (i, (name, frames)) in cases.into_iter().enumerate() {
        let rogue = Rogue::new(10_000 + i as u64).await;
        a.link.add(entry(rogue.id(), &format!("x{i}"), None)).unwrap();
        let (mut tx, mut rx) = rogue.linked(&a).await;
        let count = frames.len();
        let t = Instant::now();
        let mut write = "ok".to_string();
        for frame in frames {
            if let Err(e) = tx.send(frame).await {
                write = format!("{e}");
                break;
            }
        }
        let probe = format!("p-{i}");
        let _ = tx
            .send(frame_of(&PeerMsg::Mail(mail(&probe, "bob", "probe".into()))))
            .await;
        let after = verdict(&mut rx, &probe, Duration::from_secs(20)).await;
        let odd: Vec<String> = a
            .inbox
            .got
            .lock()
            .unwrap()
            .iter()
            .filter(|g| g.from == rogue.id() && g.id != probe)
            .map(|g| g.id.clone())
            .collect();
        accepted_bad.extend(odd.iter().map(|id| format!("{name}: {id}")));
        rows.push(json!({
            "case": name, "frames": count, "write": write,
            "a_valid_mail_on_the_same_link_after": after.unwrap_or_else(|e| e), "ms": t.elapsed().as_millis() as u64, "bad_mail_processed": odd.len(), "mem": mem().0,
        }));
        println!("case {}", rows.last().unwrap());
        a.link.remove(&rogue.id()).unwrap();
        rogue.endpoint.close().await;
    }

    // Broken framing — bytes our adapter never writes, on a stream of a listed PC after a good Hello (or before it).
    let hello_bytes = |run| {
        let Frame::Text(t) = hello(run) else { unreachable!() };
        let mut out = vec![1u8];
        out.extend(raw_frame(1, t.len() as u32, t.as_bytes()));
        out
    };
    let noise: Vec<u8> = (0..1 << 20).map(|_| rng.next() as u8).collect();
    let mut bad_mail = good("m-utf8").into_bytes();
    let at = bad_mail.windows(3).position(|w| w == b"\"x\"").unwrap() + 1;
    bad_mail[at] = 0xFF;
    let raws: Vec<(&str, Vec<u8>, bool)> = vec![
        ("no preamble, 1 MB of random bytes", noise.clone(), false),
        ("wrong preamble", vec![9, 9, 9], false),
        ("preamble, then random bytes for the Hello", [vec![1u8], noise.clone()].concat(), false),
        ("a mail before any Hello", [vec![1u8], raw_frame(1, good("m-nohello").len() as u32, good("m-nohello").as_bytes())].concat(), false),
        ("bad UTF-8 inside a mail body", [hello_bytes(1), raw_frame(1, bad_mail.len() as u32, &bad_mail)].concat(), false),
        ("unknown frame kind", [hello_bytes(1), raw_frame(77, 4, b"abcd")].concat(), false),
        ("length 4 GB", [hello_bytes(1), raw_frame(1, u32::MAX, b"abcd")].concat(), false),
        ("length one over the cap", [hello_bytes(1), raw_frame(1, MAX_FRAME_BYTES as u32 + 1, b"abcd")].concat(), false),
        ("stream ends inside a frame", [hello_bytes(1), raw_frame(1, 1000, b"abcd")].concat(), true),
        ("a frame never finished", [hello_bytes(1), raw_frame(1, 1000, b"abcd")].concat(), false),
        ("random bytes after the Hello", [hello_bytes(1), noise].concat(), false),
    ];
    for (i, (name, bytes, finish)) in raws.into_iter().enumerate() {
        let key = secret(20_000 + i as u64);
        let id = PeerId::from_bytes(public_key(&key));
        a.link.add(entry(id, &format!("y{i}"), None)).unwrap();
        let raw = iroh::Endpoint::builder(iroh::endpoint::presets::Minimal)
            .relay_mode(iroh::RelayMode::Disabled)
            .clear_ip_transports()
            .bind_addr("127.0.0.1:0")
            .unwrap()
            .secret_key(iroh::SecretKey::from_bytes(&key))
            .bind()
            .await
            .unwrap();
        let to = iroh::EndpointAddr::new(iroh::PublicKey::from_bytes(a.id.as_bytes()).unwrap())
            .with_ip_addr(a.addr);
        let conn = raw.connect(to, ALPN).await.unwrap();
        let (mut send, _recv) = conn.open_bi().await.unwrap();
        let t = Instant::now();
        let _ = tokio::time::timeout(Duration::from_secs(5), send.write_all(&bytes)).await;
        if finish {
            let _ = send.finish();
        }
        let closed = match tokio::time::timeout(Duration::from_secs(20), conn.closed()).await {
            Ok(why) => format!("{why}"),
            Err(_) => "still open after 20 s".to_string(),
        };
        let odd = a.inbox.got.lock().unwrap().iter().filter(|g| g.from == id).count();
        rows.push(json!({"case": name, "peer_sees": closed, "ms": t.elapsed().as_millis() as u64, "bad_mail_processed": odd, "mem": mem().0}));
        println!("case {}", rows.last().unwrap());
        if odd > 0 {
            accepted_bad.push(name.to_string());
        }
        a.link.remove(&id).unwrap();
        raw.close().await;
    }

    // Random datagrams at A's port.
    let udp = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let from = Instant::now();
    let mut datagrams = 0u64;
    while from.elapsed() < Duration::from_secs(5) {
        for _ in 0..50 {
            let len = 1 + rng.below(1_400) as usize;
            let junk: Vec<u8> = (0..len).map(|_| rng.next() as u8).collect();
            let _ = udp.send_to(&junk, a.addr).await;
            datagrams += 1;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    stop.store(true, Ordering::Release);
    honest.await.unwrap();
    ba.settle(PATIENCE).await;
    let got: Vec<(String, u64)> = a
        .inbox
        .got
        .lock()
        .unwrap()
        .iter()
        .filter(|g| g.from == b.id)
        .map(|g| (g.id.clone(), g.hash))
        .collect();
    let (_, rt) = ba.latency(&[]);
    report(
        "7-hostile",
        json!({
            "cases": rows, "bad_mails_processed": accepted_bad, "random_datagrams": datagrams,
            "honest_pair": ba.check(&got), "honest_ends": ba.kinds(), "honest_verdict_ms": lat(rt),
            "a_still_up": is_up(&a.link.snapshot()), "mem": mem().0, "mem_peak": mem().1,
        }),
    );
    a.link.stop().await;
    b.link.stop().await;
}

/// A listed PC that ignores every limit: large mails as fast as the line takes them, its answers never read.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "soak"]
async fn flood() {
    begin("flood");
    let (a, b) = new_pair(None).await;
    a.inbox.work_us.store(5_000, Ordering::Release);
    let rogue = Rogue::new(1).await;
    a.link.add(entry(rogue.id(), "x", None)).unwrap();
    let (mut tx, mut rx) = rogue.linked(&a).await;
    let before = mem().0;
    let total = knob("SOAK_FLOOD", 6_000);
    let text = "y".repeat(knob("SOAK_FLOOD_BODY", 60_000) as usize);
    let ba = Book::default();
    let honest = traffic(&b.link, a.id, &ba, "ba", 4, 40.0, Duration::from_secs(15), 8_192);
    let t = Instant::now();
    let (mut written, mut top) = (0u64, before);
    let mut ended = "all written".to_string();
    for n in 0..total {
        let frame = frame_of(&PeerMsg::Mail(mail(&format!("f-{n}"), "bob", text.clone())));
        match tokio::time::timeout(Duration::from_secs(20), tx.send(frame)).await {
            Ok(Ok(())) => written += 1,
            Ok(Err(e)) => {
                ended = format!("{e}");
                break;
            }
            Err(_) => {
                ended = "a write stalled for 20 s".into();
                break;
            }
        }
        if n % 100 == 0 {
            top = top.max(mem().0);
        }
    }
    let wrote_ms = t.elapsed().as_millis() as u64;
    let last = verdict(&mut rx, &format!("f-{}", total - 1), Duration::from_secs(30)).await;
    join(honest).await;
    ba.settle(PATIENCE).await;
    let flooded = a.inbox.got.lock().unwrap().iter().filter(|g| g.from == rogue.id()).count();
    let got: Vec<(String, u64)> = a
        .inbox
        .got
        .lock()
        .unwrap()
        .iter()
        .filter(|g| g.from == b.id)
        .map(|g| (g.id.clone(), g.hash))
        .collect();
    let (_, rt) = ba.latency(&[]);
    tokio::time::sleep(Duration::from_secs(3)).await;
    report(
        "7-flood",
        json!({
            "mails": total, "written": written, "write_ended": ended, "wrote_ms": wrote_ms, "last_answer": last.unwrap_or_else(|e| e),
            "flood_mails_processed": flooded, "rogue_link_live": live_links(&a.link, &rogue.id()),
            "honest_pair": ba.check(&got), "honest_ends": ba.kinds(), "honest_verdict_ms": lat(rt),
            "mem_before": before, "mem_top": top, "mem_after": mem().0, "mem_peak": mem().1,
        }),
    );
    assert_eq!(panics(), 0);
    a.link.stop().await;
    b.link.stop().await;
}
