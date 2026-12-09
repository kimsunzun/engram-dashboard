//! The leftover sweep of an ACP link (ADR-0475 decision 15): one [`Watch`] per adapter group — its birth record with the listener
//!   (`births.rs`), the exempt set and the record of the prompt in flight — and the passes that prove a cancelled turn's window
//!   clean before the next prompt.
//!
//! - Exempt is identified infrastructure only: every member alive when the link reported ready (pinned then); for an adapter
//!   launch also a CLI match (image **and** command line, never image alone) whose parent is exempt, a `cmd.exe` child of the root
//!   whose command line names the CLI, and so a CLI match under that wrapper. A CLI the launch names no command-line identity for
//!   is matched by image under its launch role only: the root's child, or the child of an exempt wrapper naming it. A native
//!   `command` agent has the ready set only.
//! - Turn-born = not exempt and created in [`T_W`, hold close) — recorded in this prompt's record or found by a pass — or a child
//!   of a turn-born process whatever its creation time (ancestry by pinned identity: parent pid and a parent creation time not
//!   after the child's). `T_W` is read after the record's fence, right before the record starts (TRD §7.3), so a birth during the
//!   fence — before the prompt is written — is outside. A recorded member needs the lower bound too: a fence that answers
//!   `NotQuiet` leaves earlier joins queued, and the listener puts them in the record once it starts. A window whose `T_W` or
//!   close could not be read on the creation-time scale is unproven.
//! - In an adapter launch, a process that looks like the CLI (a CLI match, or a wrapper naming it) whose parent is unknown or gone
//!   is never killed on its creation time alone: its wrapper's join may have been lost, so it is unproven. Unproven propagates
//!   down: a member whose ancestry runs through an unproven one is unproven, never turn-born by ancestry.
//! - A recorded member pinned without the terminate right cannot be killed: turn-born, it makes the window unproven at once.
//! - A pass: fence → list → pin what is not known → classify → kill what is turn-born and alive → wait. A turn-born member listed
//!   in a pass and then seen exited forces another pass with a fresh list; the sweep is proven only by a pass that lists no
//!   turn-born member at all. Any observation the proof needs that is missing ([`Gap`]) makes the window unproven, which the link
//!   answers with a tree replacement.
//! - Off where the platform gives no weak group handle (POSIX, ADR-0430): no watch, no sweep. A births port that cannot be set up
//!   makes every proof unproven, so every cancel replaces the tree.
//!
//! Locks: the watch lock is a leaf (fields and `Arc` clones only, plus one wall-clock read for the close cutoff in `close_window`;
//!   an `Arc<Birth>` is dropped after release). `close_window` takes the sweep slot and then the watch lock under the link's state
//!   lock; no holder of either takes the state lock or the lane. No link lock is held while a pass runs; the kill on arrival runs on
//!   the births listener, its OS calls outside every lock.
//! Command lines are matched as the CLI identity requires; a process inside the group can forge one (accepted, ADR-0475 decision 15).
// ADR-0475

use std::io;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use engram_dashboard_base::sync;
use engram_dashboard_platform::group::GroupRef;

use super::births::{now_filetime, Birth, BirthWatch, Fence, LogTag, OnRecorded, Recorder};
use super::link::Inner;
use super::turn::{self, HOLD_POLL};
use crate::transport::process_group::{Pinned, ProcessFacts, ProcessGroup, RetiringSignal};

/// The exit code of a process the sweep ends — a post-mortem tells it from the group-wide terminate (1) and the claude cleaner's.
// ADR-0275
pub(super) const SWEEP_EXIT_CODE: u32 = 0x7441;

/// How often a killed member that is still alive is terminated again.
// ADR-0475 decision 15
const RETERMINATE_EVERY: Duration = Duration::from_secs(2);

/// The shell a launcher wraps a `.cmd` CLI in (cross-spawn).
const SHELL_WRAPPER: &str = "cmd.exe";

/// Who the launch's processes are, for the exemption by role (ADR-0475 decision 15). The default is a native `command` agent with
///   no CLI identity: only the members alive at ready are exempt.
#[derive(Clone, Default)]
pub struct LaunchRoles {
    /// The root is an adapter (a Node wrapper the manifest names in `chat.adapter`): CLI matches under it are exempt by role.
    pub adapter: bool,
    pub cli: Option<CliMatch>,
}

/// The CLI's identity: a process matches when its image is `image`, its command line holds every one of `args` as a whole
///   argument after the program, and — for a script CLI — `script` is the script the interpreter runs. A native CLI is its real
///   executable (codex also `app-server`); a script CLI is Node with the package script. A native CLI with no `args` has no
///   command-line identity: it is exempt only by its launch role (`CliMatch::by_command_line`).
#[derive(Clone)]
pub struct CliMatch {
    pub image: String,
    pub args: Vec<String>,
    /// A script CLI's script: the first argument after the interpreter's options (the argv slot Node runs), never any later one.
    pub script: Option<String>,
    /// What a shell wrapper's command line names to start the CLI (the resolved path, or the shim it was followed from).
    pub named_as: Vec<String>,
}

impl CliMatch {
    /// Whether the identity reaches past the image (required args, or a script). Without it a match is the image alone, which
    ///   never makes a process infrastructure by itself.
    fn by_command_line(&self) -> bool {
        !self.args.is_empty() || self.script.is_some()
    }
}

/// The creation-time window of the prompt in flight: from its record's start `t_w` to the hold's close (open while `None`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Window {
    pub(super) t_w: u64,
    pub(super) closed_at: Option<u64>,
}

impl Window {
    fn inside(&self, create: u64) -> bool {
        create >= self.t_w && self.before_close(create)
    }

    fn before_close(&self, create: u64) -> bool {
        self.closed_at.is_none_or(|closed| create < closed)
    }
}

/// A missing observation the proof needs — the window is unproven.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Gap {
    /// The births port is not set up or no longer read.
    Port,
    /// The member list failed.
    List,
    /// A member could not be pinned.
    Pin,
    /// A member's creation time could not be read.
    Facts,
    /// A listed member, neither exempt nor recorded, vanished before it was classified.
    Vanished,
    /// A member created after the hold closed whose parent is neither exempt, nor recorded, nor pinned.
    Ancestry,
    /// A pass the proof requires could not start before the deadline.
    Deadline,
    /// A turn-born member was still alive at the bound.
    Alive,
    /// The window's start or close could not be read on the creation-time scale.
    Clock,
}

impl Gap {
    pub(super) fn label(self) -> &'static str {
        match self {
            Gap::Port => "births port unavailable",
            Gap::List => "member list failed",
            Gap::Pin => "a member could not be pinned",
            Gap::Facts => "a creation time could not be read",
            Gap::Vanished => "an unclassified member vanished",
            Gap::Ancestry => "a member's ancestry is not established",
            Gap::Deadline => "a fresh pass could not fit the deadline",
            Gap::Alive => "a turn-born member is still alive",
            Gap::Clock => "the window's time could not be read",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Class {
    Exempt,
    TurnBorn,
    Outside,
    Unproven(Gap),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Proof {
    Proven,
    Unproven(Gap),
    /// The link closed or the agent is stopping.
    Stopped,
}

/// One process a classification looks at — recorded, or pinned by a pass.
pub(super) struct Node<'a> {
    pub(super) birth: &'a Birth,
}

#[derive(Clone, Copy)]
enum Parent<'a> {
    Exempt {
        is_root: bool,
        facts: &'a ProcessFacts,
    },
    Node(usize),
}

/// The exempt set, the record and the roles a classification reads.
pub(super) struct Context<'a> {
    pub(super) roles: &'a LaunchRoles,
    pub(super) exempt: &'a [Arc<Birth>],
    /// The root's (pid, creation time).
    pub(super) root: Option<(u32, u64)>,
    pub(super) window: Window,
}

/// The class of each of `nodes`, in order.
pub(super) fn classify(ctx: &Context<'_>, nodes: &[Node<'_>]) -> Vec<Class> {
    let mut memo: Vec<Option<Class>> = vec![None; nodes.len()];
    let mut visiting = vec![false; nodes.len()];
    (0..nodes.len())
        .map(|i| class_of(ctx, nodes, i, &mut memo, &mut visiting))
        .collect()
}

fn class_of(
    ctx: &Context<'_>,
    nodes: &[Node<'_>],
    i: usize,
    memo: &mut [Option<Class>],
    visiting: &mut [bool],
) -> Class {
    if let Some(class) = memo[i] {
        return class;
    }
    if visiting[i] {
        // Equal creation times or a reused number made a cycle: the chain does not stand.
        return Class::Unproven(Gap::Ancestry);
    }
    visiting[i] = true;
    let node = &nodes[i];
    let facts = &node.birth.facts;
    let class = if is_exempt(ctx.exempt, node.birth.pid, facts.create) {
        Class::Exempt
    } else if facts.create == 0 {
        Class::Unproven(Gap::Facts)
    } else {
        let parent = parent_of(ctx, nodes, i);
        let parent_class = match parent {
            Some(Parent::Exempt { .. }) => Some(Class::Exempt),
            Some(Parent::Node(j)) => Some(class_of(ctx, nodes, j, memo, visiting)),
            None => None,
        };
        if let Some(Class::Unproven(gap)) = parent_class {
            // Ancestry through an unproven member (listed or recorded, alive or gone) proves nothing about this one.
            visiting[i] = false;
            memo[i] = Some(Class::Unproven(gap));
            return Class::Unproven(gap);
        }
        let parent_is_root = matches!(parent, Some(Parent::Exempt { is_root: true, .. }));
        let by_role = match (ctx.roles.adapter, &ctx.roles.cli) {
            (true, Some(cli)) => {
                let as_cli = if cli.by_command_line() {
                    parent_class == Some(Class::Exempt)
                } else {
                    // ADR-0475 decision 15: image alone never matches — only the launch role (the root's child, or the child of an
                    //   exempt wrapper naming the CLI) makes a same-image process the CLI.
                    let parent_facts = match parent {
                        Some(Parent::Exempt { facts, .. }) => Some(facts),
                        Some(Parent::Node(j)) => Some(&nodes[j].birth.facts),
                        None => None,
                    };
                    parent_is_root
                        || (parent_class == Some(Class::Exempt)
                            && parent_facts.is_some_and(|parent| wrapper_naming(cli, parent)))
                };
                (as_cli && cli_match(cli, facts)) || (parent_is_root && wrapper_naming(cli, facts))
            }
            _ => false,
        };
        if by_role {
            Class::Exempt
        } else if ctx.window.inside(facts.create) || parent_class == Some(Class::TurnBorn) {
            if parent.is_none() && looks_like_cli(ctx.roles, facts) {
                // Its wrapper may be exempt by role and its join lost: not proven turn-born.
                Class::Unproven(Gap::Ancestry)
            } else if node.birth.killable {
                Class::TurnBorn
            } else {
                // Pinned without the terminate right: it cannot be killed (TRD §7.3 step 5).
                Class::Unproven(Gap::Pin)
            }
        } else if facts.create < ctx.window.t_w {
            Class::Outside
        } else {
            // Created after the hold closed: it is turn-born only through a turn-born parent.
            match parent_class {
                Some(Class::Exempt | Class::Outside) => Class::Outside,
                Some(Class::Unproven(gap)) => Class::Unproven(gap),
                Some(Class::TurnBorn) | None => Class::Unproven(Gap::Ancestry),
            }
        }
    };
    visiting[i] = false;
    memo[i] = Some(class);
    class
}

fn is_exempt(exempt: &[Arc<Birth>], pid: u32, create: u64) -> bool {
    exempt
        .iter()
        .any(|e| e.pid == pid && e.facts.create == create)
}

/// The latest holder of the child's parent number born no later than the child — exempt or a node.
fn parent_of<'a>(ctx: &Context<'a>, nodes: &[Node<'_>], child: usize) -> Option<Parent<'a>> {
    let me = nodes[child].birth;
    let (ppid, create) = (me.facts.ppid, me.facts.create);
    if ppid == 0 || ppid == me.pid {
        return None;
    }
    let holds = |b: &Birth| b.pid == ppid && b.facts.create != 0 && b.facts.create <= create;
    let exempt = ctx
        .exempt
        .iter()
        .filter(|e| holds(e))
        .max_by_key(|e| e.facts.create);
    let node = nodes
        .iter()
        .enumerate()
        .filter(|(j, n)| *j != child && holds(n.birth))
        .max_by_key(|(_, n)| n.birth.facts.create);
    match (exempt, node) {
        (Some(e), Some((j, n))) if n.birth.facts.create > e.facts.create => Some(Parent::Node(j)),
        (Some(e), _) => Some(Parent::Exempt {
            is_root: ctx.root == Some((e.pid, e.facts.create)),
            facts: &e.facts,
        }),
        (None, Some((j, _))) => Some(Parent::Node(j)),
        (None, None) => None,
    }
}

/// Image **and** command line — never image alone. A script CLI's script must be the one the interpreter runs ([`script_slot`]) —
///   a tool that gets the script path as a later argument is not the CLI. A value option Node has that the list does not name takes
///   the script's slot, so such a launch is not matched (the strict side).
pub(super) fn cli_match(cli: &CliMatch, facts: &ProcessFacts) -> bool {
    if !same_path(&facts.image, &cli.image) {
        return false;
    }
    let args = split_command_line(&facts.cmdline);
    let after_program = args.get(1..).unwrap_or_default();
    if let Some(script) = &cli.script {
        if !script_slot(after_program).is_some_and(|arg| same_path(arg, script)) {
            return false;
        }
    }
    cli.args
        .iter()
        .all(|want| after_program.iter().any(|arg| same_path(arg, want)))
}

/// Node's options that take their value as the next argument.
const NODE_VALUE_OPTIONS: &[&str] = &[
    "-r",
    "--require",
    "--import",
    "--loader",
    "--experimental-loader",
    "-C",
    "--conditions",
    "--inspect-port",
    "--title",
    "--env-file",
];

/// Node's options that run code from the command line instead of a script.
const NODE_NO_SCRIPT_OPTIONS: &[&str] = &["-e", "--eval", "-p", "--print"];

/// The script the interpreter runs: the first argument that is not an option, an option of [`NODE_VALUE_OPTIONS`] written
///   without `=` consuming the next one, and the one after `--`. `None` = no script (none given, or [`NODE_NO_SCRIPT_OPTIONS`]).
fn script_slot(args: &[String]) -> Option<&String> {
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        if arg == "--" {
            return rest.next();
        }
        if !arg.starts_with('-') {
            return Some(arg);
        }
        let name = arg.split('=').next().unwrap_or_default();
        if NODE_NO_SCRIPT_OPTIONS.contains(&name) {
            return None;
        }
        if !arg.contains('=') && NODE_VALUE_OPTIONS.contains(&name) {
            rest.next();
        }
    }
    None
}

/// In an adapter launch, a process that could be infrastructure by role: a CLI match, or a wrapper naming the CLI.
fn looks_like_cli(roles: &LaunchRoles, facts: &ProcessFacts) -> bool {
    match (roles.adapter, &roles.cli) {
        (true, Some(cli)) => cli_match(cli, facts) || wrapper_naming(cli, facts),
        _ => false,
    }
}

/// A `cmd.exe` whose command line names the CLI.
fn wrapper_naming(cli: &CliMatch, facts: &ProcessFacts) -> bool {
    let file = facts.image.rsplit(['\\', '/']).next().unwrap_or_default();
    if !file.eq_ignore_ascii_case(SHELL_WRAPPER) {
        return false;
    }
    let line = facts.cmdline.to_ascii_lowercase().replace('/', "\\");
    cli.named_as
        .iter()
        .filter(|name| !name.is_empty())
        .any(|name| line.contains(&name.to_ascii_lowercase().replace('/', "\\")))
}

/// ASCII case and the path separator do not matter (Windows paths).
fn same_path(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes().zip(b.bytes()).all(|(x, y)| {
            let norm = |c: u8| {
                if c == b'/' {
                    b'\\'
                } else {
                    c.to_ascii_lowercase()
                }
            };
            norm(x) == norm(y)
        })
}

/// A command line split the way the Microsoft C runtime splits it: whitespace separates arguments outside quotes; `2n` backslashes
///   before a quote give `n` and the quote toggles quoting, `2n+1` give `n` and a literal quote; other backslashes are literal.
pub(super) fn split_command_line(line: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut in_arg = false;
    let mut quoted = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                let mut slashes = 1;
                while chars.peek() == Some(&'\\') {
                    chars.next();
                    slashes += 1;
                }
                if chars.peek() == Some(&'"') {
                    current.extend(std::iter::repeat_n('\\', slashes / 2));
                    if slashes % 2 == 1 {
                        chars.next();
                        current.push('"');
                    }
                } else {
                    current.extend(std::iter::repeat_n('\\', slashes));
                }
                in_arg = true;
            }
            '"' => {
                quoted = !quoted;
                in_arg = true;
            }
            c if c.is_whitespace() && !quoted => {
                if in_arg {
                    args.push(std::mem::take(&mut current));
                    in_arg = false;
                }
            }
            c => {
                current.push(c);
                in_arg = true;
            }
        }
    }
    if in_arg {
        args.push(current);
    }
    args
}

// ── Passes ──────────────────────────────────────────────────────────────────────────

/// What a pass reads from and does to the group — the watch; tests give a fake.
pub(super) trait Tree {
    fn fence(&self) -> Fence;
    fn member_pids(&self) -> io::Result<Vec<u32>>;
    /// Pins a member with the terminate right.
    fn pin(&self, pid: u32) -> io::Result<Option<Box<dyn Pinned>>>;
    /// A copy of the record of the prompt in flight.
    fn record(&self) -> Vec<Arc<Birth>>;
    /// The window as it stands now — read before each pass and again right before a kill decision, so a close that landed
    ///   meanwhile applies; `Err` = it became unproven.
    fn window(&self) -> Result<Window, Gap>;
    /// One terminate of a turn-born member; the outcome shows in its pin.
    fn kill(&self, birth: &Birth);
}

/// The hold thread's clock and stop: `rest` waits a moment of real time doing the hold thread's work; `false` = the link closed or
///   the agent is stopping.
pub(super) trait Pace {
    fn now(&self) -> Instant;
    fn rest(&self) -> bool;
    /// The link closed or the agent is stopping — checked before each pass.
    fn stopped(&self) -> bool;
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Bounds {
    /// A killed member not gone by then makes the window unproven.
    pub(super) kill_by: Instant,
    /// No further pass starts at or after it, beyond `late_passes`.
    pub(super) deadline: Instant,
    /// How many further passes may still start at or after `deadline` (the first pass always starts).
    pub(super) late_passes: u32,
    /// `false` = a check: a live turn-born member is a gap at once, nothing is killed.
    pub(super) kill: bool,
}

pub(super) struct Outcome {
    pub(super) proof: Proof,
    pub(super) passes: u32,
    pub(super) killed: usize,
    /// Members found exempt by role during the sweep — the watch keeps them.
    pub(super) exempt: Vec<Arc<Birth>>,
}

fn alive(birth: &Birth) -> bool {
    // A failed exit query counts as alive: it is killed and waited for, and a gap at the bound.
    !matches!(birth.pin.exited(), Ok(true))
}

/// One seen process of a sweep — recorded, or pinned from a list (kept for ancestry) — and whether this pass listed it.
struct Seen {
    birth: Arc<Birth>,
    listed: bool,
}

/// Passes until one lists no turn-born member (proven), a gap, the bounds, or a stop.
pub(super) fn sweep(
    tree: &dyn Tree,
    pace: &dyn Pace,
    roles: &LaunchRoles,
    exempt: &[Arc<Birth>],
    root: Option<(u32, u64)>,
    bounds: Bounds,
) -> Outcome {
    let mut out = Outcome {
        proof: Proof::Proven,
        passes: 0,
        killed: 0,
        exempt: Vec::new(),
    };
    // Members pinned from a list, kept across passes: a later birth's parent may have exited by then.
    let mut pinned: Vec<Arc<Birth>> = Vec::new();
    let mut late = 0;
    loop {
        if pace.stopped() {
            out.proof = Proof::Stopped;
            return out;
        }
        if out.passes > 0 && pace.now() >= bounds.deadline {
            if late >= bounds.late_passes {
                out.proof = Proof::Unproven(Gap::Deadline);
                return out;
            }
            late += 1;
        }
        out.passes += 1;
        let window = match tree.window() {
            Ok(window) => window,
            Err(gap) => {
                out.proof = Proof::Unproven(gap);
                return out;
            }
        };
        match pass(
            tree,
            roles,
            exempt,
            root,
            window,
            &mut pinned,
            &mut out.exempt,
        ) {
            Err(gap) => {
                out.proof = Proof::Unproven(gap);
                return out;
            }
            Ok(Turn { targets, exited }) => {
                if targets.is_empty() && !exited {
                    out.proof = Proof::Proven;
                    return out;
                }
                if !targets.is_empty() {
                    // Right before the decision: a close that landed since the classification takes another pass.
                    match tree.window() {
                        Ok(now) if now == window => {}
                        Ok(_) => continue,
                        Err(gap) => {
                            out.proof = Proof::Unproven(gap);
                            return out;
                        }
                    }
                    if !bounds.kill {
                        out.proof = Proof::Unproven(Gap::Alive);
                        return out;
                    }
                    if let Some(proof) = kill_and_wait(tree, pace, &targets, bounds.kill_by) {
                        out.proof = proof;
                        return out;
                    }
                    out.killed += targets.len();
                }
            }
        }
    }
}

/// What one pass found: turn-born members alive, and whether a listed turn-born member had exited.
struct Turn {
    targets: Vec<Arc<Birth>>,
    exited: bool,
}

fn pass(
    tree: &dyn Tree,
    roles: &LaunchRoles,
    exempt: &[Arc<Birth>],
    root: Option<(u32, u64)>,
    window: Window,
    pinned: &mut Vec<Arc<Birth>>,
    found_exempt: &mut Vec<Arc<Birth>>,
) -> Result<Turn, Gap> {
    if tree.fence() == Fence::NoListener {
        return Err(Gap::Port);
    }
    let record = tree.record();
    let listed = tree.member_pids().map_err(|_| Gap::List)?;
    let known_exempt: Vec<Arc<Birth>> = exempt.iter().chain(found_exempt.iter()).cloned().collect();
    let mut seen: Vec<Seen> = record
        .iter()
        .chain(pinned.iter())
        .map(|b| Seen {
            birth: Arc::clone(b),
            listed: false,
        })
        .collect();
    for pid in listed {
        if known_exempt.iter().any(|e| e.pid == pid && alive(e)) {
            continue;
        }
        // A live pin holds its number, so a live known member with this number is this member.
        if let Some(s) = seen
            .iter_mut()
            .find(|s| s.birth.pid == pid && alive(&s.birth))
        {
            s.listed = true;
            continue;
        }
        match tree.pin(pid).map_err(|_| Gap::Pin)? {
            None => {
                // Gone before its pin: a known member's exit is covered by the fresh-list rule; an unknown one was never classified.
                if known_exempt.iter().any(|e| e.pid == pid) {
                    continue;
                }
                match seen.iter_mut().find(|s| s.birth.pid == pid) {
                    Some(s) => s.listed = true,
                    None => return Err(Gap::Vanished),
                }
            }
            Some(pin) => {
                let facts = pin.facts().clone();
                if facts.create == 0 {
                    return Err(Gap::Facts);
                }
                if is_exempt(&known_exempt, pid, facts.create) {
                    continue;
                }
                if let Some(s) = seen
                    .iter_mut()
                    .find(|s| s.birth.pid == pid && s.birth.facts.create == facts.create)
                {
                    s.listed = true;
                    continue;
                }
                let birth = Arc::new(Birth {
                    pid,
                    seq: 0,
                    facts,
                    pin,
                    killable: true,
                });
                pinned.push(Arc::clone(&birth));
                seen.push(Seen {
                    birth,
                    listed: true,
                });
            }
        }
    }
    let nodes: Vec<Node<'_>> = seen.iter().map(|s| Node { birth: &s.birth }).collect();
    let ctx = Context {
        roles,
        exempt: &known_exempt,
        root,
        window,
    };
    let classes = classify(&ctx, &nodes);
    let mut turn = Turn {
        targets: Vec::new(),
        exited: false,
    };
    for (s, class) in seen.iter().zip(classes) {
        let live = alive(&s.birth);
        match class {
            Class::Exempt => {
                if !is_exempt(&known_exempt, s.birth.pid, s.birth.facts.create) {
                    found_exempt.push(Arc::clone(&s.birth));
                }
            }
            Class::Unproven(gap) if s.listed || live => return Err(gap),
            Class::TurnBorn if live => turn.targets.push(Arc::clone(&s.birth)),
            Class::TurnBorn if s.listed => turn.exited = true,
            Class::Unproven(_) | Class::TurnBorn | Class::Outside => {}
        }
    }
    Ok(turn)
}

/// Kills `targets` and waits until every one is gone, terminating again every [`RETERMINATE_EVERY`]; `Some` = it ends the sweep.
fn kill_and_wait(
    tree: &dyn Tree,
    pace: &dyn Pace,
    targets: &[Arc<Birth>],
    kill_by: Instant,
) -> Option<Proof> {
    for birth in targets {
        tree.kill(birth);
    }
    let mut last_kill = pace.now();
    loop {
        if !targets.iter().any(|b| alive(b)) {
            return None;
        }
        let now = pace.now();
        if now >= kill_by {
            return Some(Proof::Unproven(Gap::Alive));
        }
        if now.saturating_duration_since(last_kill) >= RETERMINATE_EVERY {
            for birth in targets.iter().filter(|b| alive(b)) {
                tree.kill(birth);
            }
            last_kill = now;
        }
        if !pace.rest() {
            return Some(Proof::Stopped);
        }
    }
}

// ── The watch of one adapter group ───────────────────────────────────────────────────

/// Where the window of the prompt in flight ends.
#[derive(Clone, Copy)]
enum Close {
    /// No response yet: the window is still open.
    Open,
    /// The response arrived then, on the creation-time scale.
    At(u64),
    /// The response arrived but the clock could not be read.
    Unread,
}

/// The record of the prompt in flight.
#[derive(Clone, Copy)]
struct TurnRecord {
    rec: u64,
    /// The window's start, read after the record's fence, right before the record starts; `None` = the clock could not be read.
    t_w: Option<u64>,
    close: Close,
    /// The kill point passed: a birth that goes in is classified and, when turn-born, killed on arrival.
    armed: bool,
}

impl TurnRecord {
    /// The creation-time window, or the gap that leaves it unproven.
    fn window(&self) -> Result<Window, Gap> {
        let t_w = self.t_w.ok_or(Gap::Clock)?;
        let closed_at = match self.close {
            Close::Open => None,
            Close::At(at) => Some(at),
            Close::Unread => return Err(Gap::Clock),
        };
        Ok(Window { t_w, closed_at })
    }
}

struct WatchState {
    exempt: Vec<Arc<Birth>>,
    /// A member alive at ready has no readable creation time: it can be no one's parent, so its children cannot be told exempt,
    ///   and every window of this generation is unproven.
    ready_gap: bool,
    root: Option<(u32, u64)>,
    /// The first exempt CLI match at ready — the pinned CLI of the platform confirmation.
    cli: Option<Arc<Birth>>,
    turn: Option<TurnRecord>,
}

impl WatchState {
    /// The window the passes prove, or the gap that leaves it unproven before any pass.
    fn window(&self, turn: &TurnRecord) -> Result<Window, Gap> {
        if self.ready_gap {
            return Err(Gap::Facts);
        }
        turn.window()
    }
}

/// A test fault: the sweep's kills of the processes it answers `true` for do nothing (a member that survives its terminate).
#[cfg(test)]
pub(super) type SpareSeam = Box<dyn Fn(&ProcessFacts) -> bool + Send + Sync>;

/// One adapter group's sweep state; the link holds the current generation's.
pub(super) struct Watch {
    group: Arc<ProcessGroup>,
    recorder: Arc<Recorder>,
    births: BirthWatch,
    root_pid: u32,
    roles: Arc<LaunchRoles>,
    state: Mutex<WatchState>,
    #[cfg(test)]
    pub(super) spare: Mutex<Option<SpareSeam>>,
}

fn nodes_of(births: &[Arc<Birth>]) -> Vec<Node<'_>> {
    births.iter().map(|b| Node { birth: b }).collect()
}

/// What a kill outside the passes reads right before each decision — the exempt set, the root and the window as they stand.
///   `None` = kill nothing: not armed, another record, or a window (or ready set) that cannot be read — the passes find it unproven.
type KillContext = Option<(Vec<Arc<Birth>>, Option<(u32, u64)>, Window)>;

/// The kill point and the kill on arrival, where only the record is known: each of `picks` that is turn-born and alive is killed.
///   The context is re-read right before each decision, and the record classified again when it changed, so a close that landed
///   meanwhile applies. Returns how many were killed and the picks found exempt by role.
fn kill_record(
    roles: &LaunchRoles,
    record: &[Arc<Birth>],
    picks: impl IntoIterator<Item = usize>,
    context: impl Fn() -> KillContext,
    kill: impl Fn(&Birth),
) -> (usize, Vec<Arc<Birth>>) {
    let nodes = nodes_of(record);
    let mut classified: Option<((usize, Window), Vec<Class>)> = None;
    let mut killed = 0;
    let mut found = Vec::new();
    for at in picks {
        let Some((exempt, root, window)) = context() else {
            break;
        };
        let key = (exempt.len(), window);
        if classified.as_ref().is_none_or(|(seen, _)| *seen != key) {
            let ctx = Context {
                roles,
                exempt: &exempt,
                root,
                window,
            };
            classified = Some((key, classify(&ctx, &nodes)));
        }
        let (Some((_, classes)), Some(birth)) = (&classified, record.get(at)) else {
            break;
        };
        match classes[at] {
            Class::TurnBorn if alive(birth) => {
                kill(birth);
                killed += 1;
            }
            Class::Exempt => found.push(Arc::clone(birth)),
            _ => {}
        }
    }
    (killed, found)
}

impl Watch {
    /// The watch of a new group: the births port and its listener (`acp-births`). `None` = no weak group handle on this platform —
    ///   no sweep. A port that cannot be set up is logged; every proof of that group is then unproven.
    pub(super) fn open(
        group: Option<GroupRef>,
        root_pid: u32,
        retiring: &Arc<AtomicBool>,
        roles: Arc<LaunchRoles>,
    ) -> Option<Arc<Watch>> {
        let group = Arc::new(ProcessGroup::new(group?, RetiringSignal::of(retiring)));
        let watch = Arc::new(Watch {
            group,
            recorder: Arc::new(Recorder::new()),
            births: BirthWatch::new(),
            root_pid,
            roles,
            state: Mutex::new(WatchState {
                exempt: Vec::new(),
                ready_gap: false,
                root: None,
                cli: None,
                turn: None,
            }),
            #[cfg(test)]
            spare: Mutex::new(None),
        });
        let weak = Arc::downgrade(&watch);
        let on_recorded: OnRecorded = Arc::new(move |rec, seq| {
            if let Some(watch) = weak.upgrade() {
                watch.on_arrival(rec, seq);
            }
        });
        let acquired = watch.births.ensure_with(
            &watch.group,
            &watch.recorder,
            &LogTag::new(None, root_pid),
            |body| {
                std::thread::Builder::new()
                    .name("acp-births".into())
                    .spawn(body)
                    .map(drop)
            },
            Some(on_recorded),
        );
        if acquired.is_err() {
            tracing::warn!(
                root_pid,
                "acp: the births port could not be set up; every cancel replaces the adapter tree"
            );
        }
        Some(watch)
    }

    fn state(&self) -> MutexGuard<'_, WatchState> {
        sync::lock(&self.state)
    }

    /// The exempt set (a): every member alive now, pinned with the query right; the root by its number if the list fails. A member
    ///   without a readable creation time leaves the windows of this generation unproven.
    fn take_exempt(&self) -> (usize, bool) {
        let pids = match self.group.member_pids() {
            Ok(pids) => pids,
            Err(e) => {
                tracing::warn!(
                    root_pid = self.root_pid,
                    "acp: the member list at ready failed; only the root is exempt: {e}"
                );
                vec![self.root_pid]
            }
        };
        let mut exempt = Vec::new();
        for pid in pids {
            match self.group.pin(pid, false) {
                Ok(Some(pin)) => exempt.push(Arc::new(Birth {
                    pid,
                    seq: 0,
                    facts: pin.facts().clone(),
                    pin,
                    killable: false,
                })),
                Ok(None) => {}
                Err(e) => tracing::debug!(
                    root_pid = self.root_pid,
                    pid,
                    "acp: a member at ready could not be pinned: {e}"
                ),
            }
        }
        let ready_gap = exempt.iter().any(|b| b.facts.create == 0);
        if ready_gap {
            tracing::warn!(
                root_pid = self.root_pid,
                "acp: a member at ready has no readable creation time; every cancel replaces the adapter tree"
            );
        }
        let root = exempt
            .iter()
            .find(|b| b.pid == self.root_pid)
            .map(|b| (b.pid, b.facts.create));
        let cli = self
            .roles
            .cli
            .as_ref()
            .and_then(|cli| exempt.iter().find(|b| cli_match(cli, &b.facts)).cloned());
        let summary = (exempt.len(), cli.is_some());
        let old = {
            let mut st = self.state();
            st.root = root;
            st.cli = cli;
            st.ready_gap = ready_gap;
            std::mem::replace(&mut st.exempt, exempt)
        };
        drop(old);
        summary
    }

    /// Adds members found exempt by role.
    fn promote(&self, found: Vec<Arc<Birth>>) {
        if found.is_empty() {
            return;
        }
        let mut st = self.state();
        for birth in found {
            if !is_exempt(&st.exempt, birth.pid, birth.facts.create) {
                st.exempt.push(birth);
            }
        }
    }

    /// Adds the births of a record that ends that are exempt by role.
    fn keep_exempt(&self, births: &[Arc<Birth>]) {
        let (exempt, root) = {
            let st = self.state();
            (st.exempt.clone(), st.root)
        };
        let nodes = nodes_of(births);
        let ctx = Context {
            roles: &self.roles,
            exempt: &exempt,
            root,
            // Only the exempt class is read, and no window changes it.
            window: Window {
                t_w: 0,
                closed_at: None,
            },
        };
        let found = classify(&ctx, &nodes)
            .into_iter()
            .zip(births)
            .filter(|(class, _)| *class == Class::Exempt)
            .map(|(_, b)| Arc::clone(b))
            .collect();
        self.promote(found);
    }

    fn port_usable(&self) -> bool {
        !self.recorder.port_failed()
    }

    /// One terminate with the sweep's exit code, outside every lock.
    fn kill(&self, birth: &Birth) {
        #[cfg(test)]
        if sync::lock(&self.spare)
            .as_ref()
            .is_some_and(|spare| spare(&birth.facts))
        {
            return;
        }
        let raw = birth.pin.terminate_raw(SWEEP_EXIT_CODE);
        if let Err(e) = birth.pin.classify(raw) {
            tracing::debug!(
                root_pid = self.root_pid,
                pid = birth.pid,
                "acp: a turn-born member could not be terminated: {e}"
            );
        }
    }

    /// The context of a kill outside the passes for record `rec` ([`KillContext`]), read under the watch lock.
    fn kill_context(&self, rec: u64) -> KillContext {
        let st = self.state();
        let turn = st.turn.filter(|t| t.rec == rec && t.armed)?;
        let window = st.window(&turn).ok()?;
        Some((st.exempt.clone(), st.root, window))
    }

    /// The listener's hook: once the kill point passed, a birth of the current record is classified against the window as it
    ///   stands (closed once the response arrived) and killed if turn-born ([`kill_record`]).
    fn on_arrival(&self, rec: u64, seq: u64) {
        if self.kill_context(rec).is_none() {
            return;
        }
        let record = self.recorder.copy(rec);
        let Some(at) = record.iter().position(|b| b.seq == seq) else {
            return;
        };
        let (killed, found) = kill_record(
            &self.roles,
            &record,
            [at],
            || self.kill_context(rec),
            |birth| self.kill(birth),
        );
        if killed > 0 {
            tracing::debug!(
                root_pid = self.root_pid,
                pid = record[at].pid,
                "acp: turn-born process killed on arrival"
            );
        }
        self.promote(found);
    }
}

#[cfg(test)]
impl Watch {
    /// A fence: once it answers `Quiet`, every join queued before the call went through the listener, its hook included.
    pub(super) fn settle(&self) -> Fence {
        self.recorder.fence()
    }

    /// No birth goes into the record from now on — a full record.
    pub(super) fn fill_record(&self) {
        self.recorder.cap_at(0);
    }
}

/// The pass reader over a watch and the record `rec`; `fallback` = the window the run started with, kept if the record is gone.
struct WatchTree<'a> {
    watch: &'a Watch,
    rec: u64,
    fallback: Window,
}

impl Tree for WatchTree<'_> {
    fn fence(&self) -> Fence {
        if !self.watch.port_usable() {
            return Fence::NoListener;
        }
        self.watch.recorder.fence()
    }

    fn member_pids(&self) -> io::Result<Vec<u32>> {
        self.watch.group.member_pids()
    }

    fn pin(&self, pid: u32) -> io::Result<Option<Box<dyn Pinned>>> {
        self.watch.group.pin(pid, true)
    }

    fn record(&self) -> Vec<Arc<Birth>> {
        self.watch.recorder.copy(self.rec)
    }

    fn window(&self) -> Result<Window, Gap> {
        let st = self.watch.state();
        match st.turn {
            Some(turn) if turn.rec == self.rec => st.window(&turn),
            _ => Ok(self.fallback),
        }
    }

    fn kill(&self, birth: &Birth) {
        self.watch.kill(birth);
    }
}

/// The hold thread's clock, and the hold thread's work between waits.
struct LinkPace<'a>(&'a Inner);

impl Pace for LinkPace<'_> {
    fn now(&self) -> Instant {
        self.0.clock.now()
    }

    fn rest(&self) -> bool {
        let mut st = sync::lock(&self.0.state);
        if turn::stopped(self.0, &st) {
            return false;
        }
        turn::tick(self.0, &mut st);
        let _ = sync::wait_timeout(&self.0.wake, st, HOLD_POLL);
        true
    }

    fn stopped(&self) -> bool {
        turn::stopped(self.0, &sync::lock(&self.0.state))
    }
}

// ── What the link calls ──────────────────────────────────────────────────────────────

fn current(inner: &Inner) -> Option<Arc<Watch>> {
    sync::lock(&inner.sweep).clone()
}

/// The pinned CLI of `watch` for the platform confirmation (ADR-0475 decision 16).
pub(super) fn cli_of(watch: Option<&Arc<Watch>>) -> Option<Arc<Birth>> {
    watch.and_then(|w| w.state().cli.clone())
}

/// The current generation's pinned CLI.
pub(super) fn current_cli(inner: &Inner) -> Option<Arc<Birth>> {
    cli_of(current(inner).as_ref())
}

/// A restart's step 5: the watch of the group just published.
pub(super) fn open_current(inner: &Inner, root_pid: u32) {
    if !inner.sweep_on {
        return;
    }
    let group = sync::lock(&inner.group)
        .as_ref()
        .and_then(|g| g.downgrade());
    let watch = Watch::open(group, root_pid, &inner.retiring, Arc::clone(&inner.roles));
    *sync::lock(&inner.sweep) = watch;
}

/// The exempt set of the current group, taken when the link reports ready.
pub(super) fn exempt_at_ready(inner: &Inner) {
    if let Some(watch) = current(inner) {
        let (members, cli) = watch.take_exempt();
        tracing::debug!(agent = %inner.core().id(), members, cli, "acp: exempt set taken at ready");
    }
}

/// Right before a prompt's write: a fence, then the window's `T_W` and the prompt's record (TRD §7.3: the record start is the
///   window's watermark). Returns its number. A birth during the fence is before `T_W`; an earlier join the listener puts in the
///   record after a `NotQuiet` fence is outside the window by its creation time. A record still on from an earlier prompt is
///   dropped here, keeping what it held exempt by role.
pub(super) fn start_record(inner: &Inner) -> Option<u64> {
    let watch = current(inner)?;
    if watch.port_usable() && watch.recorder.fence() == Fence::NoListener {
        tracing::debug!(agent = %inner.core().id(), "acp: no births listener at the record start");
    }
    let t_w = now_filetime();
    if t_w.is_none() {
        tracing::warn!(agent = %inner.core().id(), "acp: the clock could not be read at the record start; a cancel of this prompt replaces the adapter tree");
    }
    let (rec, left) = watch.recorder.start();
    let earlier = watch.state().turn.replace(TurnRecord {
        rec,
        t_w,
        close: Close::Open,
        armed: false,
    });
    if earlier.is_some() {
        watch.keep_exempt(&left);
    }
    drop(left);
    Some(rec)
}

/// The cancelled prompt `rec`'s response arrived: its window closes now — for the kill on arrival as for the passes (TRD §7.3
///   step 4: a birth after the close under an exempt parent is outside). Called under the state lock; the sweep slot and the
///   watch lock are leaves, taken in that order, and nothing is dropped under them. The cutoff is read inside that section, so
///   every classification against the open window saw a birth created before it.
pub(super) fn close_window(inner: &Inner, rec: Option<u64>) {
    let Some(rec) = rec else {
        return;
    };
    let slot = sync::lock(&inner.sweep);
    let Some(watch) = slot.as_ref() else {
        return;
    };
    let mut st = watch.state();
    if let Some(turn) = st.turn.as_mut().filter(|t| t.rec == rec) {
        // Read inside the publishing section: a birth classified against the open window was created before this cutoff.
        turn.close = now_filetime().map_or(Close::Unread, Close::At);
    }
}

/// The turn ended (no cancel) or its barrier passed: the record (`only` that one, when given — a later prompt may have started its
///   own) is dropped; what it held exempt by role stays exempt.
pub(super) fn end_record(inner: &Inner, only: Option<u64>) {
    let Some(watch) = current(inner) else {
        return;
    };
    let turn = {
        let mut st = watch.state();
        match st.turn {
            Some(turn) if only.is_none_or(|rec| rec == turn.rec) => st.turn.take(),
            _ => None,
        }
    };
    let Some(turn) = turn else {
        return;
    };
    let births = watch.recorder.stop(turn.rec);
    watch.keep_exempt(&births);
    drop(births);
}

/// The kill point (F3): turn-born members of the record still alive are killed ([`kill_record`]), and later births are killed on
///   arrival. A window (or ready set) that cannot be read kills nothing — the passes find it unproven and the tree is replaced.
pub(super) fn kill_point(inner: &Inner) {
    let Some(watch) = current(inner) else {
        return;
    };
    let (rec, window) = {
        let mut guard = watch.state();
        let st = &mut *guard;
        let Some(turn) = st.turn.as_mut() else {
            return;
        };
        turn.armed = true;
        let turn = *turn;
        (turn.rec, st.window(&turn))
    };
    if let Err(gap) = window {
        tracing::warn!(agent = %inner.core().id(), gap = gap.label(), "acp: cancel kill point kills nothing; the window is unproven");
        return;
    }
    let record = watch.recorder.copy(rec);
    let (killed, found) = kill_record(
        &watch.roles,
        &record,
        0..record.len(),
        || watch.kill_context(rec),
        |birth| watch.kill(birth),
    );
    watch.promote(found);
    tracing::info!(agent = %inner.core().id(), killed, "acp: cancel kill point");
}

/// Passes over the current record's window — closed once the response arrived (`close_window`), still open before. No watch (the
///   sweep is off) or no record (the prompt was never written) proves nothing is left; a window that cannot be read is unproven.
pub(super) fn run(inner: &Inner, bounds: Bounds) -> Proof {
    let Some(watch) = current(inner) else {
        return Proof::Proven;
    };
    let (exempt, root, turn, window) = {
        let st = watch.state();
        let Some(turn) = st.turn else {
            return Proof::Proven;
        };
        (st.exempt.clone(), st.root, turn, st.window(&turn))
    };
    let agent = inner.core().id();
    let window = match window {
        Ok(window) => window,
        Err(gap) => {
            tracing::warn!(%agent, check = !bounds.kill, gap = gap.label(), "acp: cancelled turn unproven before any pass");
            return Proof::Unproven(gap);
        }
    };
    let tree = WatchTree {
        watch: &watch,
        rec: turn.rec,
        fallback: window,
    };
    let outcome = sweep(&tree, &LinkPace(inner), &watch.roles, &exempt, root, bounds);
    watch.promote(outcome.exempt);
    match outcome.proof {
        Proof::Proven if outcome.killed == 0 => {
            tracing::debug!(%agent, passes = outcome.passes, check = !bounds.kill, "acp: cancelled turn swept; nothing left")
        }
        Proof::Proven => {
            tracing::info!(%agent, passes = outcome.passes, killed = outcome.killed, check = !bounds.kill, "acp: cancelled turn swept")
        }
        Proof::Unproven(gap) => {
            tracing::warn!(%agent, passes = outcome.passes, killed = outcome.killed, check = !bounds.kill, gap = gap.label(), "acp: cancelled turn unproven")
        }
        Proof::Stopped => {
            tracing::debug!(%agent, "acp: sweep stopped; the link closed or the agent is stopping")
        }
    }
    outcome.proof
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::collections::{HashMap, HashSet};
    use std::sync::atomic::AtomicUsize;

    use crate::transport::process_group::MemberKill;

    const T_W: u64 = 1_000;
    const CLOSE: u64 = 2_000;
    const ROOT: u32 = 1;
    const CLI: u32 = 2;
    const NODE: &str = r"C:\Program Files\nodejs\node.exe";
    const SCRIPT: &str = r"C:\npm\node_modules\claude-code\cli.js";
    const CODEX: &str = r"C:\npm\node_modules\codex\bin\codex.exe";
    const CODEX_CMD: &str = r"C:\npm\codex.cmd";
    const CMD: &str = r"C:\Windows\System32\cmd.exe";
    const TOOL: &str = r"C:\Windows\System32\PING.EXE";

    fn facts(ppid: u32, create: u64, image: &str, cmdline: &str) -> ProcessFacts {
        ProcessFacts {
            ppid,
            create,
            image: image.to_owned(),
            cmdline: cmdline.to_owned(),
        }
    }

    fn tool(ppid: u32, create: u64) -> ProcessFacts {
        facts(ppid, create, TOOL, "ping -n 30 127.0.0.1")
    }

    /// One fake process: a kill ends it unless it lingers.
    #[derive(Default)]
    struct Proc {
        exited: AtomicBool,
        linger: bool,
        kills: AtomicUsize,
    }

    struct FakePin {
        facts: ProcessFacts,
        proc: Arc<Proc>,
    }

    impl Pinned for FakePin {
        fn exited(&self) -> io::Result<bool> {
            Ok(self.proc.exited.load(Ordering::SeqCst))
        }
        fn wait_exit(&self, _: Duration) -> io::Result<bool> {
            self.exited()
        }
        fn facts(&self) -> &ProcessFacts {
            &self.facts
        }
        /// Refuses any exit code but the sweep's, so a test that sees a kill sees it with the right code.
        fn terminate_raw(&self, exit_code: u32) -> io::Result<()> {
            if exit_code != SWEEP_EXIT_CODE {
                return Err(io::Error::other(format!("exit code {exit_code:#x}")));
            }
            self.proc.kills.fetch_add(1, Ordering::SeqCst);
            if !self.proc.linger {
                self.proc.exited.store(true, Ordering::SeqCst);
            }
            Ok(())
        }
        fn classify(&self, raw: io::Result<()>) -> io::Result<MemberKill> {
            raw.map(|()| MemberKill::Terminated)
        }
    }

    fn birth_of(pid: u32, facts: ProcessFacts, proc: &Arc<Proc>) -> Arc<Birth> {
        Arc::new(Birth {
            pid,
            seq: 0,
            facts: facts.clone(),
            pin: Box::new(FakePin {
                facts,
                proc: Arc::clone(proc),
            }),
            killable: true,
        })
    }

    use std::sync::atomic::Ordering;

    /// A process group the passes read: processes by pid, the record, and the faults a test sets.
    #[derive(Default)]
    struct World {
        procs: Mutex<HashMap<u32, (ProcessFacts, Arc<Proc>)>>,
        record: Mutex<Vec<Arc<Birth>>>,
        no_listener: AtomicBool,
        list_fails: AtomicBool,
        pin_fails: Mutex<HashSet<u32>>,
        /// Listed, then gone before the pin.
        vanish_at_pin: Mutex<HashSet<u32>>,
        /// Listed, then exits on its own before the pass looks at it.
        exit_after_list: Mutex<HashSet<u32>>,
        /// Listed though exited — a member that just ended may stay in the list briefly.
        listed_dead: Mutex<HashSet<u32>>,
        /// Born when the pid in the key is killed — after the list that showed the killed one.
        on_kill: Mutex<HashMap<u32, Vec<(u32, ProcessFacts)>>>,
        killed: Mutex<Vec<u32>>,
        pins: Mutex<Vec<u32>>,
        lists: AtomicUsize,
        /// The window the passes read (open when unset), and from the second read on, `later_window` when set.
        window: Mutex<Option<Window>>,
        later_window: Mutex<Option<Window>>,
        window_reads: AtomicUsize,
    }

    impl World {
        fn add(&self, pid: u32, facts: ProcessFacts) -> Arc<Proc> {
            self.add_proc(pid, facts, Proc::default())
        }

        fn add_proc(&self, pid: u32, facts: ProcessFacts, proc: Proc) -> Arc<Proc> {
            let proc = Arc::new(proc);
            sync::lock(&self.procs).insert(pid, (facts, Arc::clone(&proc)));
            proc
        }

        /// The process as the listener would have recorded it.
        fn record(&self, pid: u32) {
            let (facts, proc) = sync::lock(&self.procs)
                .get(&pid)
                .cloned()
                .expect("a process");
            sync::lock(&self.record).push(birth_of(pid, facts, &proc));
        }

        /// The process as a member alive at ready.
        fn exempt(&self, pid: u32) -> Arc<Birth> {
            let (facts, proc) = sync::lock(&self.procs)
                .get(&pid)
                .cloned()
                .expect("a process");
            birth_of(pid, facts, &proc)
        }

        fn proc(&self, pid: u32) -> Arc<Proc> {
            Arc::clone(&sync::lock(&self.procs)[&pid].1)
        }

        fn killed(&self) -> Vec<u32> {
            sync::lock(&self.killed).clone()
        }
    }

    impl Tree for World {
        fn fence(&self) -> Fence {
            if self.no_listener.load(Ordering::SeqCst) {
                Fence::NoListener
            } else {
                Fence::Quiet
            }
        }

        fn member_pids(&self) -> io::Result<Vec<u32>> {
            self.lists.fetch_add(1, Ordering::SeqCst);
            if self.list_fails.load(Ordering::SeqCst) {
                return Err(io::Error::other("imitated list failure"));
            }
            let procs = sync::lock(&self.procs);
            let dead = sync::lock(&self.listed_dead);
            let mut pids: Vec<u32> = procs
                .iter()
                .filter(|(pid, (_, p))| !p.exited.load(Ordering::SeqCst) || dead.contains(pid))
                .map(|(pid, _)| *pid)
                .collect();
            drop(dead);
            pids.sort_unstable();
            for pid in sync::lock(&self.exit_after_list).drain() {
                if let Some((_, p)) = procs.get(&pid) {
                    p.exited.store(true, Ordering::SeqCst);
                }
            }
            Ok(pids)
        }

        fn pin(&self, pid: u32) -> io::Result<Option<Box<dyn Pinned>>> {
            sync::lock(&self.pins).push(pid);
            if sync::lock(&self.pin_fails).contains(&pid) {
                return Err(io::Error::from(io::ErrorKind::PermissionDenied));
            }
            let procs = sync::lock(&self.procs);
            let Some((facts, proc)) = procs.get(&pid) else {
                return Ok(None);
            };
            if sync::lock(&self.vanish_at_pin).remove(&pid) {
                proc.exited.store(true, Ordering::SeqCst);
            }
            if proc.exited.load(Ordering::SeqCst) {
                return Ok(None);
            }
            Ok(Some(Box::new(FakePin {
                facts: facts.clone(),
                proc: Arc::clone(proc),
            })))
        }

        fn record(&self) -> Vec<Arc<Birth>> {
            sync::lock(&self.record).clone()
        }

        fn window(&self) -> Result<Window, Gap> {
            let reads = self.window_reads.fetch_add(1, Ordering::SeqCst);
            let later = *sync::lock(&self.later_window);
            let first = sync::lock(&self.window).unwrap_or(Window {
                t_w: T_W,
                closed_at: None,
            });
            Ok(later.filter(|_| reads > 0).unwrap_or(first))
        }

        fn kill(&self, birth: &Birth) {
            sync::lock(&self.killed).push(birth.pid);
            let _ = birth.pin.classify(birth.pin.terminate_raw(SWEEP_EXIT_CODE));
            let born = sync::lock(&self.on_kill)
                .remove(&birth.pid)
                .unwrap_or_default();
            for (pid, facts) in born {
                self.add(pid, facts);
            }
        }
    }

    /// Virtual time: each rest moves it by [`HOLD_POLL`]; `stop_at` rests in, or at the `stop_at_check`th check before a pass, the
    ///   link is stopping.
    struct Clock {
        now: Mutex<Instant>,
        rests: AtomicUsize,
        stop_at: Option<usize>,
        checks: AtomicUsize,
        stop_at_check: Option<usize>,
    }

    impl Clock {
        fn new() -> Self {
            Self {
                now: Mutex::new(Instant::now()),
                rests: AtomicUsize::new(0),
                stop_at: None,
                checks: AtomicUsize::new(0),
                stop_at_check: None,
            }
        }

        fn at(&self, d: Duration) -> Instant {
            *sync::lock(&self.now) + d
        }
    }

    impl Pace for Clock {
        fn now(&self) -> Instant {
            *sync::lock(&self.now)
        }
        fn rest(&self) -> bool {
            let rests = self.rests.fetch_add(1, Ordering::SeqCst) + 1;
            *sync::lock(&self.now) += HOLD_POLL;
            self.stop_at.is_none_or(|stop| rests < stop)
        }
        fn stopped(&self) -> bool {
            let checks = self.checks.fetch_add(1, Ordering::SeqCst) + 1;
            self.stop_at_check.is_some_and(|stop| checks >= stop)
        }
    }

    fn native() -> LaunchRoles {
        LaunchRoles::default()
    }

    /// claude's npm-shim route: the CLI is Node running the package script.
    fn script_cli() -> LaunchRoles {
        LaunchRoles {
            adapter: true,
            cli: Some(CliMatch {
                image: NODE.to_owned(),
                args: Vec::new(),
                script: Some(SCRIPT.to_owned()),
                named_as: vec![SCRIPT.to_owned()],
            }),
        }
    }

    /// codex through its `.cmd` shim: `cmd.exe` names the shim, the CLI is the native `codex.exe app-server`.
    fn codex_cli() -> LaunchRoles {
        LaunchRoles {
            adapter: true,
            cli: Some(CliMatch {
                image: CODEX.to_owned(),
                args: vec!["app-server".to_owned()],
                script: None,
                named_as: vec![CODEX_CMD.to_owned()],
            }),
        }
    }

    /// The adapter root (alive at ready) and, under it, the CLI it started before ready.
    fn adapter_world() -> (World, Vec<Arc<Birth>>) {
        let world = World::default();
        world.add(
            ROOT,
            facts(900, 10, NODE, r#"node "C:\npm\adapter\dist\index.js""#),
        );
        world.add(
            CLI,
            facts(
                ROOT,
                20,
                NODE,
                &format!(r#""{NODE}" "{SCRIPT}" --output-format stream-json"#),
            ),
        );
        let exempt = vec![world.exempt(ROOT), world.exempt(CLI)];
        (world, exempt)
    }

    fn open() -> Window {
        Window {
            t_w: T_W,
            closed_at: None,
        }
    }

    fn closed() -> Window {
        Window {
            t_w: T_W,
            closed_at: Some(CLOSE),
        }
    }

    /// The classes of `pids` (recorded or listed alike), against `exempt`.
    fn classes_of(
        world: &World,
        roles: &LaunchRoles,
        exempt: &[Arc<Birth>],
        window: Window,
        pids: &[u32],
    ) -> Vec<Class> {
        let births: Vec<Arc<Birth>> = pids.iter().map(|&pid| world.exempt(pid)).collect();
        let nodes = nodes_of(&births);
        let ctx = Context {
            roles,
            exempt,
            root: Some((ROOT, 10)),
            window,
        };
        classify(&ctx, &nodes)
    }

    fn sweep_all(
        world: &World,
        clock: &Clock,
        roles: &LaunchRoles,
        exempt: &[Arc<Birth>],
        window: Window,
        bounds: Bounds,
    ) -> Outcome {
        *sync::lock(&world.window) = Some(window);
        sweep(world, clock, roles, exempt, Some((ROOT, 10)), bounds)
    }

    fn bounds(clock: &Clock) -> Bounds {
        Bounds {
            kill_by: clock.at(Duration::from_secs(5)),
            deadline: clock.at(Duration::from_secs(5)),
            late_passes: 0,
            kill: true,
        }
    }

    // ── Classification ──────────────────────────────────────────────────────────────

    #[test]
    fn creation_times_bound_the_window_for_unrecorded_members() {
        let (world, exempt) = adapter_world();
        world.add(10, tool(ROOT, T_W - 1));
        world.add(11, tool(ROOT, T_W));
        world.add(12, tool(ROOT, CLOSE - 1));
        world.add(13, tool(ROOT, CLOSE));
        let classes = classes_of(&world, &native(), &exempt, closed(), &[10, 11, 12, 13]);
        assert_eq!(
            classes,
            [Class::Outside, Class::TurnBorn, Class::TurnBorn, Class::Outside],
            "before T_W: outside; [T_W, close): turn-born; from the close under an exempt parent: outside"
        );
    }

    #[test]
    fn a_recorded_member_is_bounded_by_the_window_like_a_listed_one() {
        let (world, exempt) = adapter_world();
        world.add(10, tool(ROOT, T_W - 1));
        world.add(11, tool(ROOT, T_W));
        world.add(12, tool(ROOT, CLOSE));
        world.record(10);
        world.record(11);
        world.record(12);
        let record = Tree::record(&world);
        let ctx = Context {
            roles: &native(),
            exempt: &exempt,
            root: Some((ROOT, 10)),
            window: closed(),
        };
        assert_eq!(
            classify(&ctx, &nodes_of(&record)),
            [Class::Outside, Class::TurnBorn, Class::Outside],
            "a recorded birth before T_W (let in by a NotQuiet fence) or from the close is not the turn's"
        );
    }

    #[test]
    fn a_child_of_a_turn_born_member_is_turn_born_whatever_its_creation_time() {
        let (world, exempt) = adapter_world();
        world.add(10, tool(CLI, T_W + 1));
        world.add(11, tool(10, CLOSE + 50));
        let classes = classes_of(&world, &native(), &exempt, closed(), &[10, 11]);
        assert_eq!(classes, [Class::TurnBorn, Class::TurnBorn]);
    }

    #[test]
    fn a_member_born_after_the_close_with_an_unknown_parent_is_unproven() {
        let (world, exempt) = adapter_world();
        world.add(11, tool(77, CLOSE + 50));
        let classes = classes_of(&world, &native(), &exempt, closed(), &[11]);
        assert_eq!(classes, [Class::Unproven(Gap::Ancestry)]);
    }

    #[test]
    fn a_reused_parent_number_younger_than_the_child_is_not_its_parent() {
        let (world, exempt) = adapter_world();
        // Pid 10 now holds a process born after 11, so it cannot be 11's parent; 11's own parent is unknown.
        world.add(10, tool(CLI, CLOSE + 90));
        world.add(11, tool(10, CLOSE + 50));
        let classes = classes_of(&world, &native(), &exempt, closed(), &[10, 11]);
        assert_eq!(classes[1], Class::Unproven(Gap::Ancestry));
    }

    #[test]
    fn an_unreadable_creation_time_is_unproven() {
        let (world, exempt) = adapter_world();
        world.add(10, tool(ROOT, 0));
        let classes = classes_of(&world, &native(), &exempt, open(), &[10]);
        assert_eq!(classes, [Class::Unproven(Gap::Facts)]);
    }

    #[test]
    fn a_direct_cli_child_of_an_adapter_born_mid_turn_is_exempt() {
        let (world, exempt) = adapter_world();
        world.add(
            10,
            facts(ROOT, T_W + 5, NODE, &format!(r#"node "{SCRIPT}""#)),
        );
        let classes = classes_of(&world, &script_cli(), &exempt, open(), &[10]);
        assert_eq!(classes, [Class::Exempt]);
    }

    #[test]
    fn a_node_tool_child_of_a_script_cli_is_swept_as_image_alone_never_matches() {
        let (world, exempt) = adapter_world();
        world.add(
            10,
            facts(
                CLI,
                T_W + 5,
                NODE,
                r#"node "C:\work\node_modules\npm\bin\npm-cli.js" test"#,
            ),
        );
        world.add(
            11,
            facts(ROOT, T_W + 6, NODE, &format!(r#"node "{SCRIPT}.bak""#)),
        );
        let classes = classes_of(&world, &script_cli(), &exempt, open(), &[10, 11]);
        assert_eq!(classes, [Class::TurnBorn, Class::TurnBorn]);
    }

    #[test]
    fn a_cmd_wrapper_naming_the_cli_and_its_cli_child_are_exempt() {
        let world = World::default();
        world.add(ROOT, facts(900, 10, NODE, "node codex-acp.js"));
        let exempt = vec![world.exempt(ROOT)];
        world.add(
            10,
            facts(
                ROOT,
                T_W + 1,
                CMD,
                &format!(r#"C:\WINDOWS\system32\cmd.exe /d /s /c ""{CODEX_CMD}" app-server""#),
            ),
        );
        world.add(
            11,
            facts(
                10,
                T_W + 2,
                CODEX,
                &format!(r#""{CODEX}" app-server --listen stdio://"#),
            ),
        );
        world.add(
            12,
            facts(10, T_W + 3, CODEX, &format!(r#""{CODEX}" exec "ls""#)),
        );
        let classes = classes_of(&world, &codex_cli(), &exempt, open(), &[10, 11, 12]);
        assert_eq!(
            classes,
            [Class::Exempt, Class::Exempt, Class::TurnBorn],
            "the wrapper and its app-server are exempt; a codex helper without app-server is not"
        );
    }

    /// A native CLI the launch names no command-line identity for (no required args, no script).
    fn bare_native_cli() -> LaunchRoles {
        LaunchRoles {
            adapter: true,
            cli: Some(CliMatch {
                image: CODEX.to_owned(),
                args: Vec::new(),
                script: None,
                named_as: vec![CODEX_CMD.to_owned()],
            }),
        }
    }

    // ADR-0475 decision 15
    #[test]
    fn a_native_cli_without_a_command_line_identity_is_exempt_by_its_launch_role_only() {
        let world = World::default();
        world.add(ROOT, facts(900, 10, NODE, "node adapter.js"));
        world.add(CLI, facts(ROOT, 20, CODEX, &format!(r#""{CODEX}" serve"#)));
        let exempt = vec![world.exempt(ROOT), world.exempt(CLI)];
        world.add(
            10,
            facts(ROOT, T_W + 1, CODEX, &format!(r#""{CODEX}" serve"#)),
        );
        world.add(
            11,
            facts(
                ROOT,
                T_W + 2,
                CMD,
                &format!(r#"cmd.exe /d /s /c ""{CODEX_CMD}" serve""#),
            ),
        );
        world.add(
            12,
            facts(11, T_W + 3, CODEX, &format!(r#""{CODEX}" serve"#)),
        );
        world.add(
            13,
            facts(CLI, T_W + 4, CODEX, &format!(r#""{CODEX}" exec "ls""#)),
        );
        world.add(14, tool(ROOT, T_W + 5));
        world.add(
            15,
            facts(14, T_W + 6, CODEX, &format!(r#""{CODEX}" serve"#)),
        );
        let classes = classes_of(
            &world,
            &bare_native_cli(),
            &exempt,
            open(),
            &[10, 11, 12, 13, 14, 15],
        );
        assert_eq!(
            classes,
            [
                Class::Exempt,
                Class::Exempt,
                Class::Exempt,
                Class::TurnBorn,
                Class::TurnBorn,
                Class::TurnBorn
            ],
            "the root's child and the naming wrapper's child are the CLI by role; a same-image process under the exempt CLI \
             or under a turn-born tool is not"
        );
    }

    #[test]
    fn a_cmd_wrapper_that_names_no_cli_or_does_not_sit_under_the_root_is_swept() {
        let (world, exempt) = adapter_world();
        world.add(10, facts(ROOT, T_W + 1, CMD, "cmd.exe /c npm test"));
        world.add(
            11,
            facts(
                CLI,
                T_W + 2,
                CMD,
                &format!("cmd.exe /c {CODEX_CMD} app-server"),
            ),
        );
        let classes = classes_of(&world, &codex_cli(), &exempt, open(), &[10, 11]);
        assert_eq!(classes, [Class::TurnBorn, Class::TurnBorn]);
    }

    #[test]
    fn a_tool_child_of_a_native_command_root_is_swept_even_as_a_cli_match() {
        let (world, exempt) = adapter_world();
        world.add(
            10,
            facts(ROOT, T_W + 5, NODE, &format!(r#"node "{SCRIPT}""#)),
        );
        let roles = LaunchRoles {
            adapter: false,
            cli: script_cli().cli,
        };
        let classes = classes_of(&world, &roles, &exempt, open(), &[10]);
        assert_eq!(classes, [Class::TurnBorn]);
    }

    #[test]
    fn a_cli_match_under_a_turn_born_parent_is_swept() {
        let (world, exempt) = adapter_world();
        world.add(10, tool(ROOT, T_W + 1));
        world.add(11, facts(10, T_W + 2, NODE, &format!(r#"node "{SCRIPT}""#)));
        let classes = classes_of(&world, &script_cli(), &exempt, open(), &[10, 11]);
        assert_eq!(classes, [Class::TurnBorn, Class::TurnBorn]);
    }

    #[test]
    fn a_command_line_splits_as_the_c_runtime_splits_it() {
        assert_eq!(
            split_command_line(r#""C:\Program Files\x.exe" a "b c" d\"e f\\"g h" "#),
            [r"C:\Program Files\x.exe", "a", "b c", r#"d"e"#, r"f\g h"]
        );
        assert_eq!(split_command_line(r#"x """#), ["x", ""]);
        assert_eq!(split_command_line(r"x a\\b"), ["x", r"a\\b"]);
    }

    // ── Passes ──────────────────────────────────────────────────────────────────────

    #[test]
    fn a_recorded_turn_born_member_is_killed_and_a_fresh_list_proves_the_window() {
        let (world, exempt) = adapter_world();
        world.add(10, tool(CLI, T_W + 1));
        world.record(10);
        let clock = Clock::new();
        let out = sweep_all(
            &world,
            &clock,
            &script_cli(),
            &exempt,
            closed(),
            bounds(&clock),
        );
        assert_eq!(out.proof, Proof::Proven);
        assert_eq!(world.killed(), [10]);
        assert_eq!(
            (out.passes, out.killed),
            (2, 1),
            "the kill forces a second list"
        );
        assert!(
            !sync::lock(&world.pins).contains(&ROOT),
            "an exempt member was pinned"
        );
    }

    #[test]
    fn more_births_than_one_record_holds_are_found_and_killed_by_the_reconcile() {
        let (world, exempt) = adapter_world();
        let pids: Vec<u32> = (100..100 + super::super::births::BIRTH_MAX as u32 + 88).collect();
        for (i, &pid) in pids.iter().enumerate() {
            world.add(pid, tool(CLI, T_W + i as u64));
            if i < super::super::births::BIRTH_MAX {
                world.record(pid);
            }
        }
        let clock = Clock::new();
        let out = sweep_all(
            &world,
            &clock,
            &script_cli(),
            &exempt,
            closed(),
            bounds(&clock),
        );
        assert_eq!(
            out.proof,
            Proof::Proven,
            "a full record forces no replacement"
        );
        let mut killed = world.killed();
        killed.sort_unstable();
        assert_eq!(killed, pids);
    }

    #[test]
    fn a_child_born_after_the_snapshot_under_a_lost_notification_is_found_by_the_fresh_pass() {
        let (world, exempt) = adapter_world();
        // 10's join notification was lost; it spawns 11 after the first list, right as it is killed.
        world.add(10, tool(CLI, T_W + 1));
        sync::lock(&world.on_kill).insert(10, vec![(11, tool(10, CLOSE + 7))]);
        let clock = Clock::new();
        let out = sweep_all(
            &world,
            &clock,
            &script_cli(),
            &exempt,
            closed(),
            bounds(&clock),
        );
        assert_eq!(out.proof, Proof::Proven);
        assert_eq!(
            world.killed(),
            [10, 11],
            "11 is turn-born through its pinned parent"
        );
        assert_eq!(out.passes, 3);
    }

    /// A tree whose `late` process becomes alive right after the first list — born after that snapshot, its notification lost.
    struct BornAfterFirstList<'a> {
        world: &'a World,
        late: Arc<Proc>,
        listed_once: AtomicBool,
    }

    impl Tree for BornAfterFirstList<'_> {
        fn fence(&self) -> Fence {
            self.world.fence()
        }
        fn member_pids(&self) -> io::Result<Vec<u32>> {
            let listed = self.world.member_pids();
            if !self.listed_once.swap(true, Ordering::SeqCst) {
                self.late.exited.store(false, Ordering::SeqCst);
            }
            listed
        }
        fn pin(&self, pid: u32) -> io::Result<Option<Box<dyn Pinned>>> {
            self.world.pin(pid)
        }
        fn record(&self) -> Vec<Arc<Birth>> {
            Tree::record(self.world)
        }
        fn window(&self) -> Result<Window, Gap> {
            self.world.window()
        }
        fn kill(&self, birth: &Birth) {
            self.world.kill(birth)
        }
    }

    /// 10 is recorded and listed, then exits on its own; 11, its child born after that list, shows only in a fresh one.
    fn spawned_after_the_list() -> (World, Vec<Arc<Birth>>, Arc<Proc>) {
        let (world, exempt) = adapter_world();
        world.add(10, tool(CLI, T_W + 1));
        world.record(10);
        sync::lock(&world.exit_after_list).insert(10);
        let late = world.add(11, tool(10, CLOSE + 3));
        late.exited.store(true, Ordering::SeqCst);
        *sync::lock(&world.window) = Some(closed());
        (world, exempt, late)
    }

    #[test]
    fn a_recorded_parent_that_spawns_after_the_list_and_exits_forces_a_fresh_list_that_kills_the_child(
    ) {
        let (world, exempt, late) = spawned_after_the_list();
        let tree = BornAfterFirstList {
            world: &world,
            late,
            listed_once: AtomicBool::new(false),
        };
        let clock = Clock::new();
        let out = sweep(
            &tree,
            &clock,
            &script_cli(),
            &exempt,
            Some((ROOT, 10)),
            bounds(&clock),
        );
        assert_eq!(out.proof, Proof::Proven);
        assert_eq!(
            world.killed(),
            [11],
            "the child born after the list is found and killed"
        );
        assert_eq!(out.passes, 3);
    }

    #[test]
    fn a_fresh_list_that_cannot_start_before_the_deadline_is_unproven() {
        let (world, exempt, late) = spawned_after_the_list();
        let tree = BornAfterFirstList {
            world: &world,
            late,
            listed_once: AtomicBool::new(false),
        };
        let clock = Clock::new();
        let now = clock.now();
        let out = sweep(
            &tree,
            &clock,
            &script_cli(),
            &exempt,
            Some((ROOT, 10)),
            Bounds {
                kill_by: now,
                deadline: now,
                late_passes: 0,
                kill: true,
            },
        );
        assert_eq!(out.proof, Proof::Unproven(Gap::Deadline));
        assert!(world.killed().is_empty());
    }

    #[test]
    fn an_unrecorded_member_gone_before_its_pin_is_unproven() {
        let (world, exempt) = adapter_world();
        world.add(10, tool(CLI, T_W + 1));
        sync::lock(&world.vanish_at_pin).insert(10);
        let clock = Clock::new();
        let out = sweep_all(
            &world,
            &clock,
            &script_cli(),
            &exempt,
            closed(),
            bounds(&clock),
        );
        assert_eq!(out.proof, Proof::Unproven(Gap::Vanished));
        assert!(world.killed().is_empty());
    }

    #[test]
    fn a_known_member_gone_before_its_pin_is_ignored() {
        let (world, exempt) = adapter_world();
        world.add(10, tool(CLI, T_W + 1));
        world.record(10);
        world.add(11, tool(CLI, 5));
        // Both are listed; the recorded one exits before the pass looks, the other — exempt at ready — has ended and lingers in the
        //   list, so its pin finds nothing.
        let exempt: Vec<Arc<Birth>> = exempt.into_iter().chain([world.exempt(11)]).collect();
        sync::lock(&world.exit_after_list).insert(10);
        world.proc(11).exited.store(true, Ordering::SeqCst);
        sync::lock(&world.listed_dead).insert(11);
        let clock = Clock::new();
        let out = sweep_all(
            &world,
            &clock,
            &script_cli(),
            &exempt,
            closed(),
            bounds(&clock),
        );
        assert_eq!(out.proof, Proof::Proven);
        assert!(world.killed().is_empty());
        assert!(
            sync::lock(&world.pins).contains(&11),
            "the lingering exempt pid was looked at"
        );
    }

    #[test]
    fn a_pin_error_a_list_error_and_no_listener_are_unproven() {
        type Fault = fn(&World);
        let faults: [(Fault, Gap); 3] = [
            (
                |w| {
                    sync::lock(&w.pin_fails).insert(10);
                },
                Gap::Pin,
            ),
            (|w| w.list_fails.store(true, Ordering::SeqCst), Gap::List),
            (|w| w.no_listener.store(true, Ordering::SeqCst), Gap::Port),
        ];
        for (fault, gap) in faults {
            let (world, exempt) = adapter_world();
            world.add(10, tool(CLI, T_W + 1));
            fault(&world);
            let clock = Clock::new();
            let out = sweep_all(
                &world,
                &clock,
                &script_cli(),
                &exempt,
                closed(),
                bounds(&clock),
            );
            assert_eq!(out.proof, Proof::Unproven(gap));
        }
    }

    #[test]
    fn a_member_that_outlives_the_kill_bound_is_unproven_after_being_terminated_again_every_two_seconds(
    ) {
        let (world, exempt) = adapter_world();
        world.add_proc(
            10,
            tool(CLI, T_W + 1),
            Proc {
                linger: true,
                ..Proc::default()
            },
        );
        world.record(10);
        let clock = Clock::new();
        let start = clock.now();
        let out = sweep_all(
            &world,
            &clock,
            &script_cli(),
            &exempt,
            open(),
            Bounds {
                kill_by: clock.at(Duration::from_secs(5)),
                deadline: clock.at(Duration::from_secs(5)),
                late_passes: 0,
                kill: true,
            },
        );
        assert_eq!(out.proof, Proof::Unproven(Gap::Alive));
        assert_eq!(
            clock.now().saturating_duration_since(start),
            Duration::from_secs(5),
            "it waited to the bound"
        );
        assert_eq!(
            world.proc(10).kills.load(Ordering::SeqCst),
            3,
            "at 0, 2 and 4 s"
        );
    }

    #[test]
    fn a_check_finds_a_live_turn_born_member_and_kills_nothing() {
        let (world, exempt) = adapter_world();
        world.add(10, tool(CLI, T_W + 1));
        world.record(10);
        let clock = Clock::new();
        let out = sweep_all(
            &world,
            &clock,
            &script_cli(),
            &exempt,
            open(),
            Bounds {
                kill_by: clock.now(),
                deadline: clock.now(),
                late_passes: 0,
                kill: false,
            },
        );
        assert_eq!(out.proof, Proof::Unproven(Gap::Alive));
        assert!(world.killed().is_empty());
    }

    #[test]
    fn members_exempt_by_role_are_handed_back_and_spared() {
        let (world, exempt) = adapter_world();
        world.add(
            10,
            facts(ROOT, T_W + 5, NODE, &format!(r#"node "{SCRIPT}""#)),
        );
        world.add(11, tool(10, T_W + 6));
        let clock = Clock::new();
        let out = sweep_all(
            &world,
            &clock,
            &script_cli(),
            &exempt,
            closed(),
            bounds(&clock),
        );
        assert_eq!(out.proof, Proof::Proven);
        assert_eq!(
            world.killed(),
            [11],
            "the respawned CLI stays, its tool child goes"
        );
        assert_eq!(out.exempt.iter().map(|b| b.pid).collect::<Vec<_>>(), [10]);
    }

    #[test]
    fn a_stop_while_waiting_ends_the_sweep() {
        let (world, exempt) = adapter_world();
        world.add_proc(
            10,
            tool(CLI, T_W + 1),
            Proc {
                linger: true,
                ..Proc::default()
            },
        );
        world.record(10);
        let clock = Clock {
            stop_at: Some(3),
            ..Clock::new()
        };
        let out = sweep_all(
            &world,
            &clock,
            &script_cli(),
            &exempt,
            open(),
            bounds(&clock),
        );
        assert_eq!(out.proof, Proof::Stopped);
    }

    #[test]
    fn a_cli_match_needs_its_image_and_every_argument() {
        let cli = codex_cli().cli.expect("a cli");
        assert!(cli_match(
            &cli,
            &facts(
                1,
                1,
                &CODEX.to_ascii_uppercase(),
                &format!(r#""{CODEX}" app-server"#)
            )
        ));
        assert!(!cli_match(
            &cli,
            &facts(1, 1, CODEX, &format!(r#""{CODEX}" exec app-server-like"#))
        ));
        assert!(!cli_match(
            &cli,
            &facts(1, 1, NODE, &format!(r#""{NODE}" app-server"#))
        ));
        assert!(
            !cli_match(&cli, &facts(1, 1, CODEX, "app-server")),
            "the program itself is not an argument"
        );
    }

    #[test]
    fn a_script_cli_is_the_script_node_runs_not_a_later_argument() {
        let cli = script_cli().cli.expect("a cli");
        let node = |line: &str| cli_match(&cli, &facts(1, 1, NODE, line));
        assert!(node(&format!(
            r#""{NODE}" "{SCRIPT}" --output-format stream-json"#
        )));
        assert!(node(&format!(
            r#"node --max-old-space-size=4096 --no-warnings "{SCRIPT}""#
        )));
        assert!(node(&format!(r#"node -- "{SCRIPT}""#)));
        assert!(
            !node(&format!(r#"node "C:\work\tool.js" "{SCRIPT}""#)),
            "the script path as an ordinary argument of another script"
        );
        assert!(
            !node(&format!(
                r#"node --require "C:\work\hook.js" "C:\work\tool.js" "{SCRIPT}""#
            )),
            "the script slot holds tool.js"
        );
        assert!(node(&format!(r#"node -r "C:\work\hook.js" "{SCRIPT}""#)));
        assert!(node(&format!(
            r#"node --require=C:\work\hook.js --import x --title t "{SCRIPT}""#
        )));
        assert!(
            !node(&format!(r#"node -e "require('x')" "{SCRIPT}""#)),
            "eval runs no script"
        );
        assert!(!node(&format!(r#"node -p 1 "{SCRIPT}""#)));
        assert!(!node("node"), "no script at all");
        // A native CLI keeps its rule: the image and its arguments anywhere after the program.
        let codex = codex_cli().cli.expect("a cli");
        assert!(cli_match(
            &codex,
            &facts(1, 1, CODEX, &format!(r#""{CODEX}" --verbose app-server"#))
        ));
    }

    #[test]
    fn a_cli_lookalike_with_an_unknown_parent_is_unproven_not_turn_born() {
        let (world, exempt) = adapter_world();
        // 10: the CLI under a wrapper whose join was lost or that exited; 11: a wrapper naming the CLI under an unknown parent;
        //   12: a tool with an unknown parent; 13: a CLI match under the turn-born tool 12.
        world.add(10, facts(50, T_W + 1, NODE, &format!(r#"node "{SCRIPT}""#)));
        world.add(
            11,
            facts(
                51,
                T_W + 2,
                CMD,
                &format!(r#"cmd.exe /d /s /c "node "{SCRIPT}"""#),
            ),
        );
        world.add(12, tool(52, T_W + 3));
        world.add(13, facts(12, T_W + 4, NODE, &format!(r#"node "{SCRIPT}""#)));
        assert_eq!(
            classes_of(&world, &script_cli(), &exempt, open(), &[10, 11, 12, 13]),
            [
                Class::Unproven(Gap::Ancestry),
                Class::Unproven(Gap::Ancestry),
                Class::TurnBorn,
                Class::TurnBorn
            ]
        );
        // A native command agent has no exemption by role: creation time decides.
        assert_eq!(
            classes_of(&world, &native(), &exempt, open(), &[10, 11, 12, 13]),
            [Class::TurnBorn; 4]
        );
    }

    #[test]
    fn a_cli_child_whose_wrapper_exited_before_the_list_is_unproven_and_not_killed() {
        let (world, exempt) = adapter_world();
        world.add(10, facts(50, T_W + 2, NODE, &format!(r#"node "{SCRIPT}""#)));
        let clock = Clock::new();
        let out = sweep_all(
            &world,
            &clock,
            &script_cli(),
            &exempt,
            closed(),
            bounds(&clock),
        );
        assert_eq!(out.proof, Proof::Unproven(Gap::Ancestry));
        assert!(world.killed().is_empty());
    }

    #[test]
    fn the_kill_point_re_reads_the_window_before_each_decision() {
        let (world, exempt) = adapter_world();
        // 10 is born under the exempt root after the close; 11 inside the window.
        world.add(10, tool(ROOT, CLOSE + 5));
        world.add(11, tool(ROOT, T_W + 1));
        world.record(10);
        world.record(11);
        let record = Tree::record(&world);
        let reads = AtomicUsize::new(0);
        // The close lands between the first decision (11) and the second (10).
        let context = || -> KillContext {
            let closed_at = (reads.fetch_add(1, Ordering::SeqCst) > 0).then_some(CLOSE);
            Some((
                exempt.clone(),
                Some((ROOT, 10)),
                Window {
                    t_w: T_W,
                    closed_at,
                },
            ))
        };
        let killed = Mutex::new(Vec::new());
        let (count, _) = kill_record(&native(), &record, [1, 0], context, |b| {
            sync::lock(&killed).push(b.pid)
        });
        assert_eq!((count, sync::lock(&killed).clone()), (1, vec![11]));
        // No context (not armed, an unreadable window or ready set): nothing is killed.
        let (count, _) = kill_record(
            &native(),
            &record,
            [0, 1],
            || None,
            |_| panic!("killed without a context"),
        );
        assert_eq!(count, 0);
    }

    #[test]
    fn a_close_that_lands_between_a_pass_and_its_kill_takes_another_pass() {
        let (world, exempt) = adapter_world();
        // Born under the exempt root after the close: turn-born only while the window reads open.
        world.add(10, tool(ROOT, CLOSE + 5));
        *sync::lock(&world.later_window) = Some(closed());
        let clock = Clock::new();
        let out = sweep_all(
            &world,
            &clock,
            &script_cli(),
            &exempt,
            open(),
            bounds(&clock),
        );
        assert_eq!(out.proof, Proof::Proven);
        assert!(world.killed().is_empty());
        assert_eq!(out.passes, 2);
    }

    #[test]
    fn a_join_before_t_w_that_a_not_quiet_fence_left_queued_goes_into_the_record_and_is_not_killed()
    {
        let (world, exempt) = adapter_world();
        world.add(10, tool(ROOT, T_W - 5));
        world.record(10);
        let clock = Clock::new();
        let out = sweep_all(
            &world,
            &clock,
            &script_cli(),
            &exempt,
            closed(),
            bounds(&clock),
        );
        assert_eq!(out.proof, Proof::Proven);
        assert!(world.killed().is_empty());
    }

    #[test]
    fn a_recorded_turn_born_member_pinned_without_the_terminate_right_is_unproven() {
        let (world, exempt) = adapter_world();
        let proc = world.add(10, tool(CLI, T_W + 1));
        let mut birth = birth_of(10, tool(CLI, T_W + 1), &proc);
        Arc::get_mut(&mut birth).expect("one owner").killable = false;
        sync::lock(&world.record).push(birth);
        let clock = Clock::new();
        let out = sweep_all(
            &world,
            &clock,
            &script_cli(),
            &exempt,
            closed(),
            bounds(&clock),
        );
        assert_eq!(out.proof, Proof::Unproven(Gap::Pin));
        assert!(
            world.killed().is_empty(),
            "nothing waits on a kill that cannot happen"
        );
    }

    #[test]
    fn a_stop_between_passes_ends_the_sweep() {
        let (world, exempt) = adapter_world();
        world.add(10, tool(CLI, T_W + 1));
        world.record(10);
        let clock = Clock {
            stop_at_check: Some(2),
            ..Clock::new()
        };
        let out = sweep_all(
            &world,
            &clock,
            &script_cli(),
            &exempt,
            closed(),
            bounds(&clock),
        );
        assert_eq!(out.proof, Proof::Stopped);
        assert_eq!(
            out.passes, 1,
            "the kill of the first pass needs a second, which the stop prevents"
        );
    }

    #[test]
    fn a_check_may_take_one_fresh_pass_past_its_deadline_and_no_more() {
        for (late_passes, proof) in [(0, Proof::Unproven(Gap::Deadline)), (1, Proof::Proven)] {
            // 10 is recorded and listed, then exits on its own: a fresh list must follow, after the deadline.
            let (world, exempt) = adapter_world();
            world.add(10, tool(CLI, T_W + 1));
            world.record(10);
            sync::lock(&world.exit_after_list).insert(10);
            let clock = Clock::new();
            let now = clock.now();
            let out = sweep_all(
                &world,
                &clock,
                &script_cli(),
                &exempt,
                open(),
                Bounds {
                    kill_by: now,
                    deadline: now,
                    late_passes,
                    kill: false,
                },
            );
            assert_eq!(out.proof, proof, "{late_passes} late passes");
        }
    }

    #[test]
    fn a_window_whose_time_or_ready_set_cannot_be_read_is_unproven_before_any_pass() {
        let turn = |t_w, close| TurnRecord {
            rec: 1,
            t_w,
            close,
            armed: false,
        };
        let state = |ready_gap| WatchState {
            exempt: Vec::new(),
            ready_gap,
            root: None,
            cli: None,
            turn: None,
        };
        let window = |r: Result<Window, Gap>| r.map(|w| (w.t_w, w.closed_at));
        assert_eq!(
            window(state(false).window(&turn(Some(T_W), Close::Open))),
            Ok((T_W, None))
        );
        assert_eq!(
            window(state(false).window(&turn(Some(T_W), Close::At(CLOSE)))),
            Ok((T_W, Some(CLOSE)))
        );
        assert_eq!(
            window(state(false).window(&turn(None, Close::Open))),
            Err(Gap::Clock)
        );
        assert_eq!(
            window(state(false).window(&turn(Some(T_W), Close::Unread))),
            Err(Gap::Clock)
        );
        assert_eq!(
            window(state(true).window(&turn(Some(T_W), Close::Open))),
            Err(Gap::Facts),
            "a member at ready without a creation time"
        );
    }

    #[test]
    fn a_member_whose_ancestry_runs_through_an_unproven_one_is_unproven_and_not_killed() {
        let (world, exempt) = adapter_world();
        // 10: a CLI lookalike with an unknown parent (its wrapper's join lost), recorded, then gone before the list; 11: a CLI match
        //   it started, alive; 12: a tool 11 started.
        let gone = world.add(10, facts(50, T_W + 1, NODE, &format!(r#"node "{SCRIPT}""#)));
        world.add(11, facts(10, T_W + 2, NODE, &format!(r#"node "{SCRIPT}""#)));
        world.add(12, tool(11, T_W + 3));
        world.record(10);
        world.record(11);
        gone.exited.store(true, Ordering::SeqCst);
        assert_eq!(
            classes_of(&world, &script_cli(), &exempt, open(), &[10, 11, 12]),
            [Class::Unproven(Gap::Ancestry); 3]
        );
        let clock = Clock::new();
        let out = sweep_all(
            &world,
            &clock,
            &script_cli(),
            &exempt,
            closed(),
            bounds(&clock),
        );
        assert_eq!(out.proof, Proof::Unproven(Gap::Ancestry));
        assert!(world.killed().is_empty());
    }
}
