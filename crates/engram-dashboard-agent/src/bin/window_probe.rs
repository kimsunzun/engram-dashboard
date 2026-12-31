//! A program for windows that shows none — the kind the end of a plain terminal spares (ADR-0604). `tests/terminal.rs` starts it by typing
//!   its command line into a shell: `engram-window-probe <role> <folder>`.
//!
//! - `pid` — ends at once.
//! - `wait` — runs.
//! - `parent` — starts a console program without a window, its number in `<folder>/started.pid`, and runs.
//! - `launches <program> <arguments>` — runs that without a window, waits for its end, leaves `<folder>/launched` and runs.
//! - `leaves <program> <arguments>` — the same, but ends then.
//! - `attached` — attaches to the console of the shell and writes to it without end.
//!
//! Every role first leaves its own number and its parent's in `<folder>/<role>.pid`. A role that runs ends when that file is taken away, and
//!   by itself after [`LIFETIME`], so a test that breaks leaves nothing behind.
// ADR-0604
#![windows_subsystem = "windows"]

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use engram_dashboard_platform::process::process_parent_table;
use engram_dashboard_platform::spawn::hide_console_window;
use engram_dashboard_platform::testing::attach_to_parent_console;

const LIFETIME: Duration = Duration::from_secs(90);

fn main() {
    let mut args = std::env::args_os().skip(1);
    let (Some(role), Some(folder)) = (args.next(), args.next().map(PathBuf::from)) else {
        std::process::exit(2);
    };
    let role = role.to_string_lossy().into_owned();
    let own = std::process::id();
    let table = process_parent_table().unwrap_or_default();
    let parent = table.iter().find(|(pid, _)| *pid == own);
    let sign = folder.join(format!("{role}.pid"));
    publish(
        &sign,
        &format!("{own} {}", parent.map_or(0, |(_, parent)| *parent)),
    );
    let ends = Instant::now() + LIFETIME;
    let over = || !sign.exists() || Instant::now() >= ends;
    let mut started = None;
    match role.as_str() {
        "pid" => return,
        "wait" => {}
        "parent" => {
            let mut ping = Command::new("ping");
            ping.args(["-n", "90", "127.0.0.1"]);
            hide_console_window(&mut ping);
            let child = ping.spawn().expect("start ping");
            publish(&folder.join("started.pid"), &child.id().to_string());
            started = Some(child);
        }
        "launches" | "leaves" => {
            let mut launcher = Command::new(args.next().expect("a program"));
            launcher.args(args);
            hide_console_window(&mut launcher);
            launcher.status().expect("run the launcher");
            publish(&folder.join("launched"), "");
            if role == "leaves" {
                return;
            }
        }
        "attached" => {
            assert!(attach_to_parent_console(), "no console to attach to");
            let console = std::fs::OpenOptions::new().write(true).open("CONOUT$");
            let mut console = console.expect("open the console");
            publish(&folder.join("writes"), "");
            while !over() && console.write_all(b"from the window program\r\n").is_ok() {}
        }
        _ => std::process::exit(2),
    }
    while !over() {
        std::thread::sleep(Duration::from_millis(50));
    }
    if let Some(mut child) = started {
        let _ = child.kill();
        let _ = child.wait();
    }
}

/// A reader sees the whole text or no file.
fn publish(file: &Path, text: &str) {
    let staged = file.with_extension("tmp");
    std::fs::write(&staged, text).expect("write");
    std::fs::rename(&staged, file).expect("publish");
}
