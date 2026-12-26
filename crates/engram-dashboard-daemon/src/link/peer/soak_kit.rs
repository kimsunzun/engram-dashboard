//! THROWAWAY load-test kit (two-PC link soak, never to be merged): seeded randomness, text bodies, latency numbers, private memory, a panic
//!   counter and a lossy UDP hop on 127.0.0.1.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Once};
use std::time::Duration;

use tokio::net::UdpSocket;

pub(crate) struct Rng(u64);

impl Rng {
    pub(crate) fn new(seed: u64) -> Self {
        Self(seed)
    }
    pub(crate) fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    /// 0..n
    pub(crate) fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }
    /// A body size from 1 byte to `max`, log-uniform, with the two ends drawn on purpose now and then.
    pub(crate) fn size(&mut self, max: usize) -> usize {
        match self.below(40) {
            0 => 1,
            1 => max,
            _ => {
                let bits = (max as f64).log2();
                let x = self.below(1_000_000) as f64 / 1_000_000.0;
                (2f64.powf(x * bits) as usize).clamp(1, max)
            }
        }
    }
}

pub(crate) fn seed() -> u64 {
    std::env::var("SOAK_SEED")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(20_261_227)
}

/// An environment number, or the default.
pub(crate) fn knob(name: &str, default: u64) -> u64 {
    std::env::var(name)
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(default)
}

const BITS: [&str; 12] = [
    "hello ",
    "한글 메일 ",
    "가나다",
    "🙂",
    "👨‍👩‍👧‍👦",
    "🇰🇷",
    "\n",
    "\"q\" \\ ",
    "\t",
    "<b>&amp;</b>",
    "é ",
    "0123456789",
];

/// Text of exactly `len` bytes.
pub(crate) fn body(rng: &mut Rng, len: usize) -> String {
    let mut out = String::with_capacity(len);
    while out.len() < len {
        let bit = BITS[rng.below(BITS.len() as u64) as usize];
        if out.len() + bit.len() <= len {
            out.push_str(bit);
        } else {
            out.push('x');
        }
    }
    out
}

pub(crate) fn hash(text: &str) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for b in text.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// `{n, p50, p95, p99, max}` in milliseconds.
pub(crate) fn lat(mut all: Vec<Duration>) -> serde_json::Value {
    if all.is_empty() {
        return serde_json::json!({"n": 0});
    }
    all.sort();
    let at = |q: f64| {
        let i = ((all.len() as f64 * q).ceil() as usize).clamp(1, all.len()) - 1;
        (all[i].as_secs_f64() * 1e6).round() / 1e3
    };
    serde_json::json!({"n": all.len(), "p50": at(0.5), "p95": at(0.95), "p99": at(0.99), "max": at(1.0)})
}

static PANICS: AtomicUsize = AtomicUsize::new(0);

/// Counts every panic of this process (tasks included) and turns the log on (`RUST_LOG`).
pub(crate) fn begin(name: &str) {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let old = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            PANICS.fetch_add(1, Ordering::AcqRel);
            old(info);
        }));
        let _ = tracing_subscriber::fmt()
            .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
            .with_ansi(false)
            .with_writer(std::io::stderr)
            .try_init();
    });
    println!("{name}: seed {}", seed());
}

pub(crate) fn panics() -> usize {
    PANICS.load(Ordering::Acquire)
}

pub(crate) fn report(scenario: &str, mut value: serde_json::Value) {
    value["scenario"] = scenario.into();
    value["seed"] = seed().into();
    value["panics"] = panics().into();
    println!("SOAK {value}");
}

#[repr(C)]
#[derive(Default)]
struct MemCounters {
    cb: u32,
    faults: u32,
    peak_ws: usize,
    ws: usize,
    q1: usize,
    q2: usize,
    q3: usize,
    q4: usize,
    pagefile: usize,
    peak_pagefile: usize,
    private: usize,
}

#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn GetCurrentProcess() -> isize;
    fn K32GetProcessMemoryInfo(process: isize, out: *mut MemCounters, cb: u32) -> i32;
}

/// This process's private memory and its peak commit, MiB.
pub(crate) fn mem() -> (f64, f64) {
    let mut m = MemCounters::default();
    #[cfg(windows)]
    unsafe {
        let cb = std::mem::size_of::<MemCounters>() as u32;
        m.cb = cb;
        K32GetProcessMemoryInfo(GetCurrentProcess(), &mut m, cb);
    }
    let mib = |b: usize| ((b as f64 / 1048576.0) * 10.0).round() / 10.0;
    (mib(m.private), mib(m.peak_pagefile))
}

/// A UDP hop: whatever reaches `addr` goes on to the target and back, late, lost or not at all as set.
pub(crate) struct Hop {
    pub(crate) addr: SocketAddr,
    pub(crate) cut: AtomicBool,
    /// Lost packets per 10 000, each way.
    pub(crate) loss: AtomicU64,
    pub(crate) delay_us: AtomicU64,
    pub(crate) jitter_us: AtomicU64,
    /// Bytes a second each way; 0 = no limit (a queue over 300 ms long drops).
    pub(crate) rate: AtomicU64,
    pub(crate) passed: AtomicU64,
    pub(crate) lost: AtomicU64,
    rng: Mutex<Rng>,
    /// When each way's line is free again.
    free: [Mutex<tokio::time::Instant>; 2],
}

impl Hop {
    pub(crate) async fn start(target: SocketAddr) -> Arc<Self> {
        let front = Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap());
        let hop = Arc::new(Self {
            addr: front.local_addr().unwrap(),
            cut: AtomicBool::new(false),
            loss: AtomicU64::new(0),
            delay_us: AtomicU64::new(0),
            jitter_us: AtomicU64::new(0),
            rate: AtomicU64::new(0),
            passed: AtomicU64::new(0),
            lost: AtomicU64::new(0),
            rng: Mutex::new(Rng::new(seed() ^ 0xA5A5)),
            free: [
                Mutex::new(tokio::time::Instant::now()),
                Mutex::new(tokio::time::Instant::now()),
            ],
        });
        let this = hop.clone();
        tokio::spawn(async move {
            let mut backs: HashMap<SocketAddr, Arc<UdpSocket>> = HashMap::new();
            let mut buf = vec![0u8; 65536];
            loop {
                // An ICMP "port unreachable" of an earlier send surfaces here as an error on Windows — read on.
                let Ok((n, from)) = front.recv_from(&mut buf).await else {
                    continue;
                };
                let back = match backs.get(&from) {
                    Some(back) => back.clone(),
                    None => {
                        let back = Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap());
                        backs.insert(from, back.clone());
                        let (this, front, reader) = (this.clone(), front.clone(), back.clone());
                        tokio::spawn(async move {
                            let mut buf = vec![0u8; 65536];
                            loop {
                                let Ok((n, _)) = reader.recv_from(&mut buf).await else {
                                    continue;
                                };
                                this.pass(front.clone(), from, buf[..n].to_vec(), 1);
                            }
                        });
                        back
                    }
                };
                this.pass(back, target, buf[..n].to_vec(), 0);
            }
        });
        hop
    }

    fn pass(self: &Arc<Self>, via: Arc<UdpSocket>, to: SocketAddr, data: Vec<u8>, way: usize) {
        let (dice, wobble) = {
            let mut rng = self.rng.lock().unwrap();
            (
                rng.below(10_000),
                rng.below(self.jitter_us.load(Ordering::Acquire) + 1),
            )
        };
        if self.cut.load(Ordering::Acquire) || dice < self.loss.load(Ordering::Acquire) {
            self.lost.fetch_add(1, Ordering::AcqRel);
            return;
        }
        let now = tokio::time::Instant::now();
        let mut at = now;
        let rate = self.rate.load(Ordering::Acquire);
        if rate > 0 {
            let mut free = self.free[way].lock().unwrap();
            let start = (*free).max(now);
            if start - now > Duration::from_millis(300) {
                self.lost.fetch_add(1, Ordering::AcqRel);
                return;
            }
            *free = start + Duration::from_secs_f64(data.len() as f64 / rate as f64);
            at = *free;
        }
        at += Duration::from_micros(self.delay_us.load(Ordering::Acquire) + wobble);
        self.passed.fetch_add(1, Ordering::AcqRel);
        tokio::spawn(async move {
            if at > now {
                tokio::time::sleep_until(at).await;
            }
            let _ = via.send_to(&data, to).await;
        });
    }
}
