//! Domain types (wire representation). Mirrors the serialized form of the agent crate's `types` / `profile`.
//! ★Do not make `agent` depend on this crate to merge the duplication★ — agent being protocol-independent is an invariant (canonical = the
//!   `[dependencies]` comment of
//! `crates/engram-dashboard-agent/Cargo.toml`).
//! ★The usage limit types (`Usage*`) are not mirrors★ — they are the daemon's answer shape and deliberately differ from agent `usage`'s
//!   observation types (sign · age · expiry); do not match them.

use ts_rs::TS;

use crate::ids::{AgentId, ProfileId};

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, TS)]
#[serde(tag = "type")]
#[ts(export)]
pub enum AgentStatus {
    /// A launch waiting for its runtime adapter to be installed — no process yet; the row leaves the list when the
    ///   launch opens, fails or is stopped. Not live: input is refused and mail is parked.
    // ADR-0475
    Preparing {
        runtime: RuntimeRef,
    },
    Running,
    Exiting,
    Exited {
        code: Option<i32>,
    },
    Failed {
        message: String,
    },
    Killed,
}

/// The runtime adapter a preparing launch waits for — a plugin id and its key in that plugin's runtime lock, the same pair
///   as [`RuntimeAdapterEntry`].
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub struct RuntimeRef {
    pub plugin: String,
    pub adapter: String,
}

/// Per-area capability (prevents a bool explosion).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub struct Capabilities {
    pub input: InputCaps,
    pub output: OutputCaps,
    pub control: ControlCaps,
    pub session: SessionCaps,
    pub model: ModelCaps,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub struct InputCaps {
    pub raw: bool,
    pub message: bool,
    pub attachment: bool,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub struct OutputCaps {
    pub terminal_bytes: bool,
    /// Whether it is a structured stream (NDJSON) (ADR-0044).
    /// `#[serde(default)]` (FIX 3): a field newly added in M1, so even receiving old wire without this field (old daemon/frontend)
    /// it tolerantly deserializes as false (the same additive·tolerant approach as sibling `output_format` —
    /// PROTOCOL_VERSION kept). ts-rs does not mark serde(default) as optional, so the TS is still
    /// `structured: boolean` (non-optional) — the frontend needs no change.
    #[serde(default)]
    pub structured: bool,
    pub markdown: bool,
    pub tool_events: bool,
    pub usage: bool,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub struct ControlCaps {
    pub resize: bool,
    pub interrupt: bool,
    pub cancel: bool,
    pub graceful_shutdown: bool,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub struct SessionCaps {
    pub resume: bool,
    pub snapshot: bool,
    pub cwd_env: bool,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub struct ModelCaps {
    pub select: bool,
    pub temperature: bool,
    pub max_tokens: bool,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub struct AgentInfo {
    #[ts(type = "string")]
    pub id: AgentId,
    /// Display name (single source of truth is ProfileRegistry; if absent, the first 8 chars of the id).
    pub name: String,
    pub cwd: String,
    pub status: AgentStatus,
    pub cols: u16,
    pub rows: u16,
    /// ★An **opaque marker** pointing at one incarnation★ — a random number drawn anew per incarnation, so **its order has no
    /// meaning**. Comparison uses only equal/unequal (do not derive "newer" from magnitude, ADR-0163). The receiver uses this
    /// value to decide "is the output stream I am reading now the same stream as before" — the resubscribe trigger·deps are not this
    /// field but observation of the authoritative registry (ADR-0164 decision 8).
    /// It does not outlive the daemon process — after a restart, even the same agent comes back with a different marker.
    pub epoch: u32,
    pub capabilities: Capabilities,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, TS)]
#[serde(tag = "type")]
#[ts(export)]
pub enum RestoreOutcome {
    Resumed,
    Started,
    FreshFallback {
        old_sid: Option<String>,
        new_sid: String,
        reason: String,
    },
    Blocked {
        reason: String,
    },
    Failed {
        reason: String,
    },
    /// The agent waits for its runtime adapter — it opens once the adapter is installed; `auto_restore` is kept.
    Preparing,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub struct RestoreReport {
    #[ts(type = "string")]
    pub agent_id: AgentId,
    pub epoch: u32,
    pub outcome: RestoreOutcome,
}

// ── Profile wire mirror (phase4 step 1) ──────────────────────────────────────────────
//
// agent is protocol-independent (§1), so these independent types of the same JSON shape are kept; the daemon does the explicit agent↔wire
//   conversion
// (no reflection round trip — the agent_info_to_wire pattern). Matches the frontend `src/api/types.ts`
//   AgentProfile/AgentCommand/RestartPolicy character for character.

/// Terminal=PTY interactive, StreamJson=headless NDJSON.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub enum AgentOutputFormat {
    #[default]
    Terminal,
    StreamJson,
}

/// Envelope format wire type (ADR-0096/0103) — the value of the format switch the daemon uses when wrapping A→B messages.
/// The render rules (exact strings·attributes) are owned solely by the daemon's `control::ingress` — this wire type carries only the switch
/// value (design·assembly is the daemon's, this crate is a pure wire contract). Same name as the actual render enum (daemon side) but a separate type.
///
/// ★serde lowercase (load-bearing)★: with `#[serde(rename_all="lowercase")]` the wire JSON serializes as `"colon"`/`"xml"`
/// (lowercase variant names) — the contract that lets the `set_envelope_format({format:"xml"})` invoke JSON deserialize
/// as is (a surface operators/LLMs call by hand, so lowercase is natural). Other wire
/// enums (AgentOutputFormat etc.) are PascalCase, but this type is exposed directly on the invoke surface, so it stays lowercase.
/// ★Default = Xml★: `#[default]` — consistent with the daemon's global state initial value (ADR-0103 default flip). The wire default itself
/// is not used in the wiring because SetEnvelopeFormat.format is not `#[serde(default)]` (always explicit), but if it diverged from the operating default,
/// future code calling `EnvelopeFormat::default()` would be misled, so it is kept identical to the daemon default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum EnvelopeFormat {
    /// `<message from="{sender}" ...>{body}</message>` — structured envelope, operating default (ADR-0103).
    #[default]
    Xml,
    /// `{sender}: {body}` — human chat convention, a remaining switch (ADR-0103 — not deleted).
    Colon,
}

/// Wire mirror of agent `profile::AgentLaunch` — what an agent launches: an agent harness by id, or a plain program. Carried by
/// the profile wire (`AgentProfile.command`) and by the two create packets (`SpawnByCwd.launch` · `CreateProfile.launch`).
// ADR-0441
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, TS)]
#[serde(tag = "kind")]
#[ts(export)]
pub enum AgentSpawnCommand {
    /// An agent harness. `harness` = its id (`harness.list`; any case — the daemon folds it and refuses an id it does not
    /// accept with the unknown-harness wording). `mode`: absent = the door's default (a create packet only — the profile wire
    /// always carries it). `extra_args` = the user's additional arguments excluding those the harness assembles; absent = none.
    Harness {
        harness: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        mode: Option<AgentOutputFormat>,
        #[serde(default)]
        extra_args: Vec<String>,
    },
    /// A plain program — not a harness. Only read: a profile of development data can hold it, and both create packets refuse it — PowerShell and
    /// Command Prompt are terminals ([`crate::AgentCommand::OpenTerminal`], ADR-0603).
    Program { program: String, args: Vec<String> },
}

/// The usage wire's vendor word (`UsageSubscribe.vendors` · `UsageLimitSnapshot.vendor` · `RefreshUsageLimits`) — kept as a closed
/// vocabulary until the usage wire is rewritten; the spawn packets carry harness ids ([`AgentSpawnCommand`]).
/// ★The accepted spelling is case-insensitive and trimmed · **the emitted spelling is lowercase only**★ (every id entry folds,
/// ADR-0441); widening the emitting side would make the ts-rs union diverge, so [`Serialize`](serde::Serialize) stays as the derive.
// `Ord` = declaration order — no meaning, used only as the key of an ordered set (the shell's usage interest `BTreeSet`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum AgentBackendKind {
    Claude,
    Codex,
}

impl AgentBackendKind {
    /// All wire words — ★the only place the spelling is written★ (`ALL` and the refusal of an unknown word below take them from here). Harness ids
    /// are not checked here — the daemon validates them. Must equal what
    /// `#[serde(rename_all = "lowercase")]` emits; measured by `tests::backend_kind_serializes_exactly_the_declared_words`.
    const WORDS: &'static [&'static str] = &["claude", "codex"];

    /// (variant, wire notation) pairs — the only table deserialization uses to go back from a word to a variant.
    const ALL: &'static [(AgentBackendKind, &'static str)] = &[
        (AgentBackendKind::Claude, Self::WORDS[0]),
        (AgentBackendKind::Codex, Self::WORDS[1]),
    ];
}

/// ★Received as `String`, not `&str`★ (as sibling [`AgentFailureKind`]): one escape sends serde_json down the scratch path, the borrowed `&str` fails, and **the whole message** breaks.
/// ★Unknown words are refused, not absorbed★ (unlike that sibling): folding would silently launch a backend different from the requested one.
impl<'de> serde::Deserialize<'de> for AgentBackendKind {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let raw = <String as serde::Deserialize>::deserialize(d)?;
        let folded = raw.trim().to_ascii_lowercase();
        AgentBackendKind::ALL
            .iter()
            .find(|(_, word)| *word == folded)
            .map(|(kind, _)| *kind)
            .ok_or_else(|| serde::de::Error::unknown_variant(&raw, AgentBackendKind::WORDS))
    }
}

/// **Reserved — not a dead field.** Behavior not implemented, but ADR-0016 "revisit later" is in effect (decision 2026-06-18).
/// Removing it drags agent·ts-rs bindings·frontend along + causes a PROTOCOL_VERSION bump → do not remove.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub enum RestartPolicy {
    Never,
    OnCrash,
    Always,
}

/// Declares the "last failure" vocabulary **in one list** — enum · wire notation · full list · two-way serialization come from one expansion.
///
/// ★Reason to exist = keep half-done edits from compiling★: with hand-written tables, fixing one side when adding a variant still builds, and then serialize emits a
/// string deserialize folds into `Other` — the round trip breaks and the screen shows the generic message forever.
/// ★Wire strings are derived from the variant names with `stringify!`★, as is the TS union ts-rs emits, so the two are structurally the same (the golden in `messages.rs`
/// re-checks against the generated `.ts`).
// ADR-0172
macro_rules! declare_failure_kinds {
    (
        $( $(#[$vmeta:meta])* $variant:ident ),+ $(,)?
        ; absorbing = $absorbing:ident
    ) => {
        /// Same as agent `failure::AgentFailureKind`. The kind vocabulary of the 「last failure」 — **the screen messages are not
        /// here**: the kind → {worth retrying · message · suggested action} table is owned by the frontend
        /// (ADR-0172 decision 5 · ADR-0173).
        ///
        /// ★A separate axis from the status (`AgentStatus`), so they are not merged★ — the combination "running but holding a last failure" must be
        ///   expressible for the screen's 「running wins」 rule to hold.
        /// ★To add variants, fix only the one `declare_failure_kinds!` call★ — you cannot write them here directly.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, TS)]
        #[ts(export)]
        pub enum AgentFailureKind {
            $( $(#[$vmeta])* $variant, )+
        }

        impl AgentFailureKind {
            /// Full vocabulary = (variant, wire notation), built from the same list as the enum.
            const ALL: &'static [(AgentFailureKind, &'static str)] =
                &[ $( (AgentFailureKind::$variant, stringify!($variant)), )+ ];

            /// Full vocabulary — the axis the golden compares with the generated TS union.
            pub fn all() -> impl Iterator<Item = &'static (AgentFailureKind, &'static str)> {
                AgentFailureKind::ALL.iter()
            }

            /// Only the names of the same list as above.
            pub fn wire_names() -> impl Iterator<Item = &'static str> {
                AgentFailureKind::ALL.iter().map(|(_, name)| *name)
            }

            /// Wire notation — the variant name as is (`stringify!`).
            fn as_wire_str(self) -> &'static str {
                match self {
                    $( AgentFailureKind::$variant => stringify!($variant), )+
                }
            }
        }

        impl serde::Serialize for AgentFailureKind {
            fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                s.serialize_str(self.as_wire_str())
            }
        }

        /// Folds an unknown kind into the absorbing variant — **the only device protecting old peers when the vocabulary grows**.
        ///
        /// ★The accident it prevents★: this type is **inside** the profile struct, so a plain derive would fail decoding of the **whole** `AgentProfile` message on one new
        ///   variant string — that profile disappears, and an old-build shell's receiver **silently discards** decode failures.
        /// ★Rust-side half of the frontend contract★: `src/components/agent/failureKinds.ts` does the same fail-open (`table[kind] ?? Other`).
        /// ★Only **unknown strings** are absorbed★: non-strings like `42`·`[]`·`{}` stay errors — swallowing everything would show a failure message on an item with no failure.
        /// ★Received as `String`, not `&str`★: a borrowed `&str` fails on any escape (serde_json takes the scratch path: `invalid type: string, expected a borrowed string`),
        ///   breaking **the whole message**; `from_value`/`from_reader` too.
        impl<'de> serde::Deserialize<'de> for AgentFailureKind {
            fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                let raw = <String as serde::Deserialize>::deserialize(d)?;
                Ok(AgentFailureKind::ALL
                    .iter()
                    .find(|(_, name)| *name == raw)
                    .map(|(kind, _)| *kind)
                    .unwrap_or(AgentFailureKind::$absorbing))
            }
        }
    };
}

declare_failure_kinds! {
    /// There is no real conversation to resume — an item that died without exchanging a single word.
    NoConversationToResume,
    /// Could not launch the process.
    SpawnFailed,
    /// Started to resume but exited within the observation window.
    EarlyExitAfterResume,
    /// The producer could not classify it — **and** the spot where the consumer absorbs unknown vocabulary.
    Other,
    /// The runtime adapter the launch waited for could not be installed, or its launch failed after it was — the profile's
    ///   `last_failure_reason` says why.
    RuntimeFailed,
    ; absorbing = Other
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub struct AgentProfile {
    #[ts(type = "string")]
    pub id: ProfileId,
    pub name: String,
    /// User-specified display name override (ADR-0061 enrichment — tree rename). `Some` → shown as is, `None` → derived from the cwd
    /// basename (existing behavior unchanged). The frontend tree uses this value as the preferred display name
    /// instead of `name` (`name` is the CreateProfile name/ad-hoc cwd string, so it is unsuitable as a display name).
    #[serde(default)]
    #[ts(type = "string | null")]
    pub display_name: Option<String>,
    /// Tree hierarchy parent profile id (ADR-0072). `Some` → this profile is a child of that parent (tree indentation), `None` →
    /// top level (root). One-level nesting·parent deletion=promotion to root rules are the daemon's (reparent).
    /// `#[serde(default)]`, so old wire without this field → None (root, PROTOCOL_VERSION kept — same shape as display_name).
    #[serde(default)]
    #[ts(type = "string | null")]
    pub parent_id: Option<ProfileId>,
    pub command: AgentSpawnCommand,
    /// Normalized cwd.
    pub cwd: String,
    /// ※No credentials (persisted in plain text).
    pub env: Vec<(String, String)>,
    #[ts(type = "string | null")]
    pub backend_session_id: Option<String>,
    #[ts(type = "string[]")]
    pub old_session_ids: Vec<String>,
    // ADR-0163: the live marker, and `0` is an ordinary value of it — only the profile file writes a fixed `0` (agent `profile.rs`
    //   `AgentProfile::epoch`); do not carry that skip or placeholder to the wire.
    pub epoch: u32,
    pub auto_restore: bool,
    pub restart_policy: RestartPolicy,
    /// Crash guard counter (reset to 0 on manual restart). **Reserved** — behavior not implemented, ADR-0016 in effect.
    pub restart_count: u32,
    /// Failed (auto-restore suspend) reason — persists across cold boot, excluded from auto-restore until a manual wake-up (ADR-0016).
    /// **Reserved** — behavior not implemented but in effect per ADR-0016, do not remove (causes a version bump).
    #[ts(type = "string | null")]
    pub failed_reason: Option<String>,
    /// The kind of this item's last activation failure (ADR-0172). `null` = no failure record.
    ///
    /// ★Lives only in daemon memory★ — the agent-side original is `#[serde(skip)]`, so it is not in the profile file, and it disappears
    ///   when the daemon restarts (it survives an app window restart).
    /// `#[serde(default)]`, so old wire without this field → None (PROTOCOL_VERSION kept — the same additive shape as display_name·
    /// parent_id). An unknown **value** is absorbed into `Other` (the `Deserialize` impl of `AgentFailureKind` — that doc is
    /// canonical for why it is needed).
    #[serde(default)]
    pub last_failure: Option<AgentFailureKind>,
    /// The reason text of `last_failure` when its producer has one (a preparing launch's failure); `null` otherwise. Same
    ///   lifetime and incarnation scope as `last_failure` — daemon memory only.
    #[serde(default)]
    #[ts(type = "string | null")]
    pub last_failure_reason: Option<String>,
    pub created_at: i64,
    pub last_active: i64,
    /// Last process start time (for records·debugging, not used for the reset decision).
    #[ts(type = "number | null")]
    pub last_start_at: Option<i64>,
}

/// Matches agent `types::OutputChunk`.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub struct SnapshotChunk {
    #[ts(type = "number")]
    pub seq: u64,
    #[serde(with = "serde_bytes")]
    #[ts(type = "number[]")]
    pub data: Vec<u8>,
}

// ── Usage limits wire (subscription-based — the client subscribes to a vendor and the daemon sends whenever it changes) ──────────────

/// The usage state of one vendor·account — one sheet the daemon sends to connections that subscribed to that vendor
/// ([`AgentEvent::UsageLimitsUpdated`](crate::AgentEvent::UsageLimitsUpdated)).
///
/// ★Time field rule★: the only absolute time is [`UsageWindow::resets_at`] (epoch seconds the server gave). The other time
///   fields (`age_secs`·`next_attempt_in_secs`·`retry_in_secs`) are **relative seconds as of the moment this sheet was taken**, so the receiver
///   reads them by adding the time elapsed since receipt — so they do not wobble even if the two wall clocks disagree or rewind.
/// ★The status text is built by the receiver with translation keys★ — status travels as code + numbers. The exception = `detail` (the classification word `kind`·
///   the upstream original `upstream` are shown as is without translation).
/// ★A `null` window·`null` number means 「unknown」, not 0★ — must not be drawn as 0%.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub struct UsageLimitSnapshot {
    pub vendor: AgentBackendKind,
    /// The account within the same vendor — always `"default"` for now (the default login of the daemon env).
    pub account_key: String,
    pub five_hour: Option<UsageWindow>,
    pub weekly: Option<UsageWindow>,
    /// Per-model weekly windows. Empty array = none.
    pub model_scoped: Vec<UsageScopedWindow>,
    pub plan: Option<String>,
    /// The query is still in progress — this sheet's values are from before that query, and the result goes to subscribed connections as a new
    /// sheet when the query ends.
    pub in_flight: bool,
    /// The values above are valid even when not `Ready` — a failure does not erase the last known values.
    /// The exception is `Unavailable` — it carries no values.
    pub state: UsageVendorState,
    /// A monotonic number for this area (vendor·account) — +1 whenever anything changes. The receiver keeps only the maximum per area within the same connection (socket)
    /// and drops smaller ones. When a new socket comes up it forgets that memory — when the daemon restarts it counts again from 0.
    #[ts(type = "number")]
    pub revision: u64,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub struct UsageWindow {
    /// Percentage 0–100 of the amount **used** (not remaining). The producer rounds it to the fourth decimal place before carrying it (agent
    /// `PCT_SCALE` in `usage/normalize.rs`) — the receiver shows the remaining amount as `floor(100 − used_pct)` without correction, so
    /// keeping the binary floating-point tail (0.55 × 100 = 55.00000000000001) from crossing an integer boundary relies on that rounding.
    pub used_pct: Option<f64>,
    /// Reset time, epoch seconds.
    #[ts(type = "number | null")]
    pub resets_at: Option<u64>,
    /// Seconds elapsed since this value was observed.
    #[ts(type = "number")]
    pub age_secs: u64,
    /// The daemon confirmed the reset elapsed — once set, it stays until a new value comes for this window (even if the wall clock rewinds).
    pub expired: bool,
}

/// One per-model weekly window. `label` = the display name the vendor gave.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub struct UsageScopedWindow {
    pub label: String,
    pub window: UsageWindow,
}

/// The status code of a vendor query. `detail` of the five abnormal ones = why it is in that state (`null` if absent — the cause is unknown).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, TS)]
#[serde(tag = "kind")]
#[ts(export)]
pub enum UsageVendorState {
    Ready,
    /// That vendor's CLI is missing.
    NotInstalled {
        detail: Option<UsageStateDetail>,
    },
    /// Auth error — login is needed.
    NeedsLogin {
        detail: Option<UsageStateDetail>,
    },
    /// The query worked but this account has no limit info (logged out · API key account · a token without profile permission, etc.)
    /// — the snapshot has no window values.
    Unavailable {
        detail: Option<UsageStateDetail>,
    },
    /// Other failures. `next_attempt_in_secs` = seconds left until the next automatic query — always defined (if there is no reference point, the end of the refusal
    /// or now), 0 if already past.
    Failed {
        #[ts(type = "number")]
        next_attempt_in_secs: u64,
        detail: Option<UsageStateDetail>,
    },
    /// The upstream refused the query. Until these seconds pass, even a forced refresh does not send a query.
    Rejected {
        #[ts(type = "number")]
        retry_in_secs: u64,
        detail: Option<UsageStateDetail>,
    },
}

/// The cause of an abnormal state.
///
/// `kind` = classification word (e.g. `rate_limits_null`·`claude_error`·`rpc_error`·`limits_unavailable`·`timeout`).
/// ★A string, not an enum★ — so an old shell never fails to read the whole snapshot even as classifications grow. The receiver
///   shows it as is without translating.
/// `code` = the number the upstream gave (Codex JSON-RPC `error.code`). `upstream` = the upstream original — the sender
///   trimmed it in this order: mask secrets → whitespace-like controls (tab·newline·CR·VT·FF·NEL·U+2028/2029) become spaces, other controls·
///   invisible format characters become U+FFFD → cut to 200 chars. The receiver does not need to sanitize again.
/// ★`Debug` prints `upstream` only as a char count★ — so the original never goes to a log wherever it is printed with `{:?}`.
///   The original is seen only by the wire (`Serialize`) and comparison (`PartialEq`).
#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub struct UsageStateDetail {
    pub kind: String,
    #[ts(type = "number | null")]
    pub code: Option<i64>,
    pub upstream: Option<String>,
}

impl std::fmt::Debug for UsageStateDetail {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        struct CharCount(usize);
        impl std::fmt::Debug for CharCount {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                write!(f, "<{} chars>", self.0)
            }
        }
        f.debug_struct("UsageStateDetail")
            .field("kind", &self.kind)
            .field("code", &self.code)
            .field(
                "upstream",
                &self.upstream.as_ref().map(|s| CharCount(s.chars().count())),
            )
            .finish()
    }
}

// ── Plugin runtime store (ADR-0469) ──────────────────────────────────────────────────────────────

/// Where one runtime entry (the pinned Node.js or an adapter) stands — the word of [`RuntimeEntry`]. Terminal: `Ready`,
/// `Override`, `Failed` and `Unavailable`; a receiver showing a non-terminal one asks `runtime.status` again every 5 s.
// ADR-0469
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub enum RuntimeState {
    /// Not installed in this run — `reason` says why (no lock in this build, no Node build for this host, prefetch off).
    Unavailable,
    Queued,
    Downloading,
    Verifying,
    Unpacking,
    Installing,
    /// Installed in the store — `path` is its folder.
    Ready,
    /// Found ready in the user's override copy — `path` is its folder.
    Override,
    /// `reason` says why, `url` names the origin of a failed download.
    Failed,
}

/// One runtime entry — the same shape as a `runtime.status` row, so a receiver reads the answer and the push alike. The
/// fields its `state` does not name are `null`.
// ADR-0469
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub struct RuntimeEntry {
    pub state: RuntimeState,
    /// `Unavailable` · `Failed`: why, redacted — otherwise `null`.
    pub reason: Option<String>,
    /// `Failed`: the origin (`scheme://host[:port]`) of the download that failed — never a path; otherwise `null`.
    pub url: Option<String>,
    /// `Ready` · `Override`: the folder — otherwise `null`.
    pub path: Option<String>,
    /// `Downloading`: the bytes so far — otherwise `null`.
    #[ts(type = "number | null")]
    pub bytes: Option<u64>,
    /// `Downloading`: the announced length, when the server gave one — otherwise `null`.
    #[ts(type = "number | null")]
    pub total: Option<u64>,
}

/// One adapter a plugin demands: the plugin id, its key in that plugin's runtime lock, and where it stands.
// ADR-0469
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub struct RuntimeAdapterEntry {
    pub plugin: String,
    pub adapter: String,
    pub entry: RuntimeEntry,
}

/// The runtime store's progress ([`AgentEvent::RuntimeChanged`](crate::AgentEvent::RuntimeChanged), the same value as
/// `runtime.status`). `revision` only grows within one daemon run and starts again at 0 when the daemon restarts: a
/// receiver keeps the largest it saw on one connection and forgets it when it reconnects.
// ADR-0469
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub struct RuntimeSnapshot {
    #[ts(type = "number")]
    pub revision: u64,
    pub node: RuntimeEntry,
    pub adapters: Vec<RuntimeAdapterEntry>,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A harness launch without `mode` (a create packet leaving the door's default) reads as `None` — never as a pinned mode.
    // ADR-0441
    #[test]
    fn a_harness_launch_without_mode_reads_as_no_mode() {
        let packet = r#"{ "kind": "Harness", "harness": "codex", "extra_args": ["--foo"] }"#;
        let cmd: AgentSpawnCommand = serde_json::from_str(packet).expect("deserialize packet");
        assert_eq!(
            cmd,
            AgentSpawnCommand::Harness {
                harness: "codex".to_string(),
                mode: None,
                extra_args: vec!["--foo".to_string()],
            }
        );
    }

    /// Carried values come back as is — with the item above alone, it would be green even if this type **pinned** a mode.
    #[test]
    fn codex_spawn_command_roundtrips_both_modes() {
        for mode in [AgentOutputFormat::Terminal, AgentOutputFormat::StreamJson] {
            let cmd = AgentSpawnCommand::Harness {
                harness: "codex".to_string(),
                mode: Some(mode),
                extra_args: vec![],
            };
            let json = serde_json::to_string(&cmd).expect("serialize");
            assert_eq!(
                serde_json::from_str::<AgentSpawnCommand>(&json).expect("deserialize"),
                cmd,
                "{json}"
            );
        }
    }

    /// The usage wire's vendor word folds case and trims like every id entry (ADR-0441).
    #[test]
    fn backend_kind_accepts_any_casing() {
        for (raw, want) in [
            ("claude", AgentBackendKind::Claude),
            ("Claude", AgentBackendKind::Claude),
            ("CLAUDE", AgentBackendKind::Claude),
            (" claude ", AgentBackendKind::Claude),
            ("codex", AgentBackendKind::Codex),
            ("Codex", AgentBackendKind::Codex),
            ("CODEX", AgentBackendKind::Codex),
            ("codex\t", AgentBackendKind::Codex),
        ] {
            let got: AgentBackendKind =
                serde_json::from_value(serde_json::Value::String(raw.to_string()))
                    .unwrap_or_else(|e| panic!("'{raw}' must be accepted: {e}"));
            assert_eq!(got, want, "{raw}");
        }
    }

    /// The tolerance covers only **spelling** — unknown words are refused as is, and the message lists the expected words.
    #[test]
    fn backend_kind_still_rejects_a_word_it_does_not_know() {
        let err = serde_json::from_value::<AgentBackendKind>(serde_json::Value::String(
            "codx".to_string(),
        ))
        .expect_err("unknown word is refused");
        let text = err.to_string();
        assert!(text.contains("codx"), "{text}");
        assert!(text.contains("claude") && text.contains("codex"), "{text}");
    }

    /// The emitted spelling does not change — the profile file and the ts-rs union read this value.
    #[test]
    fn backend_kind_serializes_exactly_the_declared_words() {
        for (kind, word) in AgentBackendKind::ALL {
            assert_eq!(
                serde_json::to_value(kind).expect("serialize"),
                serde_json::Value::String((*word).to_string())
            );
        }
        assert_eq!(
            AgentBackendKind::ALL.len(),
            AgentBackendKind::WORDS.len(),
            "the word table and the pair table diverged"
        );
    }

    // ── Usage limits wire ──

    fn usage_window(used_pct: Option<f64>) -> UsageWindow {
        UsageWindow {
            used_pct,
            resets_at: Some(1_900_000_000),
            age_secs: 42,
            expired: false,
        }
    }

    fn usage_snapshot(state: UsageVendorState) -> UsageLimitSnapshot {
        UsageLimitSnapshot {
            vendor: AgentBackendKind::Codex,
            account_key: "default".to_string(),
            five_hour: Some(usage_window(Some(37.5))),
            weekly: None,
            model_scoped: vec![UsageScopedWindow {
                label: "opus".to_string(),
                window: usage_window(None),
            }],
            plan: Some("pro".to_string()),
            in_flight: true,
            state,
            revision: 7,
        }
    }

    fn detail(code: Option<i64>, upstream: Option<&str>) -> UsageStateDetail {
        UsageStateDetail {
            kind: "rpc_error".to_string(),
            code,
            upstream: upstream.map(str::to_string),
        }
    }

    /// Measures the whole shape at once — partial assertions let renames·notation changes of unchecked fields pass.
    #[test]
    fn usage_snapshot_serializes_to_the_exact_wire_shape() {
        let snap = usage_snapshot(UsageVendorState::Failed {
            next_attempt_in_secs: 840,
            detail: Some(detail(Some(-32603), Some("internal error"))),
        });
        assert_eq!(
            serde_json::to_value(&snap).expect("serialize"),
            serde_json::json!({
                "vendor": "codex",
                "account_key": "default",
                "five_hour": {
                    "used_pct": 37.5, "resets_at": 1_900_000_000u64, "age_secs": 42,
                    "expired": false
                },
                "weekly": null,
                "model_scoped": [{
                    "label": "opus",
                    "window": {
                        "used_pct": null, "resets_at": 1_900_000_000u64, "age_secs": 42,
                        "expired": false
                    }
                }],
                "plan": "pro",
                "in_flight": true,
                "state": {
                    "kind": "Failed",
                    "next_attempt_in_secs": 840,
                    "detail": { "kind": "rpc_error", "code": -32603, "upstream": "internal error" }
                },
                "revision": 7
            })
        );
    }

    /// The six states round-trip with only code + relative seconds + cause — the five abnormal ones run both with and without `detail`, the two with
    /// fields run both a value and `null`. The tag `kind` (state) and `detail.kind` (classification) live together in one JSON.
    #[test]
    fn every_usage_vendor_state_roundtrips_inside_a_snapshot() {
        let full = || Some(detail(Some(429), Some("slow down")));
        let bare = || {
            Some(UsageStateDetail {
                kind: "timeout".to_string(),
                code: None,
                upstream: None,
            })
        };
        let full_json =
            serde_json::json!({ "kind": "rpc_error", "code": 429, "upstream": "slow down" });
        let bare_json = serde_json::json!({ "kind": "timeout", "code": null, "upstream": null });
        let cases = [
            (
                UsageVendorState::Ready,
                serde_json::json!({ "kind": "Ready" }),
            ),
            (
                UsageVendorState::NotInstalled { detail: None },
                serde_json::json!({ "kind": "NotInstalled", "detail": null }),
            ),
            (
                UsageVendorState::NotInstalled { detail: bare() },
                serde_json::json!({ "kind": "NotInstalled", "detail": bare_json }),
            ),
            (
                UsageVendorState::NeedsLogin { detail: None },
                serde_json::json!({ "kind": "NeedsLogin", "detail": null }),
            ),
            (
                UsageVendorState::NeedsLogin { detail: full() },
                serde_json::json!({ "kind": "NeedsLogin", "detail": full_json }),
            ),
            (
                UsageVendorState::Unavailable { detail: None },
                serde_json::json!({ "kind": "Unavailable", "detail": null }),
            ),
            (
                UsageVendorState::Unavailable { detail: bare() },
                serde_json::json!({ "kind": "Unavailable", "detail": bare_json }),
            ),
            (
                UsageVendorState::Failed {
                    next_attempt_in_secs: 0,
                    detail: None,
                },
                serde_json::json!({ "kind": "Failed", "next_attempt_in_secs": 0, "detail": null }),
            ),
            (
                UsageVendorState::Failed {
                    next_attempt_in_secs: 90,
                    detail: full(),
                },
                serde_json::json!({
                    "kind": "Failed", "next_attempt_in_secs": 90, "detail": full_json
                }),
            ),
            (
                UsageVendorState::Rejected {
                    retry_in_secs: 600,
                    detail: None,
                },
                serde_json::json!({ "kind": "Rejected", "retry_in_secs": 600, "detail": null }),
            ),
            (
                UsageVendorState::Rejected {
                    retry_in_secs: 600,
                    detail: full(),
                },
                serde_json::json!({ "kind": "Rejected", "retry_in_secs": 600, "detail": full_json }),
            ),
        ];
        for (state, want) in cases {
            let snap = usage_snapshot(state);
            let json = serde_json::to_value(&snap).expect("serialize");
            assert_eq!(json["state"], want);
            assert_eq!(
                serde_json::from_value::<UsageLimitSnapshot>(json).expect("deserialize"),
                snap
            );
        }
    }

    /// A packet without the `detail` key (a daemon from before this field) reads as `None` — so a single state does not collapse the whole snapshot
    /// with a deserialization failure.
    #[test]
    fn usage_vendor_state_without_detail_key_reads_as_none() {
        let cases = [
            (
                r#"{ "kind": "NotInstalled" }"#,
                UsageVendorState::NotInstalled { detail: None },
            ),
            (
                r#"{ "kind": "NeedsLogin" }"#,
                UsageVendorState::NeedsLogin { detail: None },
            ),
            (
                r#"{ "kind": "Unavailable" }"#,
                UsageVendorState::Unavailable { detail: None },
            ),
            (
                r#"{ "kind": "Failed", "next_attempt_in_secs": 5 }"#,
                UsageVendorState::Failed {
                    next_attempt_in_secs: 5,
                    detail: None,
                },
            ),
            (
                r#"{ "kind": "Rejected", "retry_in_secs": 7 }"#,
                UsageVendorState::Rejected {
                    retry_in_secs: 7,
                    detail: None,
                },
            ),
        ];
        for (raw, want) in cases {
            assert_eq!(
                serde_json::from_str::<UsageVendorState>(raw).expect(raw),
                want
            );
        }
    }

    /// `{:?}` does not emit the original — it emits only the char count (not bytes). Wire·comparison are the original as is.
    #[test]
    fn usage_state_detail_debug_hides_upstream_text() {
        let secret = "token=sk-비밀값"; // hangul-ok
        let d = detail(Some(1), Some(secret));
        let dbg = format!("{d:?}");
        assert!(!dbg.contains("sk-") && !dbg.contains("비밀"), "{dbg}"); // hangul-ok
        assert!(
            dbg.contains(&format!("<{} chars>", secret.chars().count())),
            "{dbg}"
        );
        assert!(
            dbg.contains("rpc_error") && dbg.contains("Some(1)"),
            "{dbg}"
        );
        let nested = format!(
            "{:#?}",
            UsageVendorState::NeedsLogin {
                detail: Some(d.clone())
            }
        );
        assert!(!nested.contains("sk-"), "{nested}");
        assert_eq!(
            serde_json::to_value(&d).expect("serialize")["upstream"],
            secret
        );
        assert_eq!(
            format!("{:?}", detail(None, None)),
            r#"UsageStateDetail { kind: "rpc_error", code: None, upstream: None }"#
        );
    }

    /// The TS shape the frontend receives — if u64·i64 fields leak as `bigint`, the type diverges from code receiving a JSON number.
    #[test]
    fn usage_ts_shapes_use_number_for_every_time_field() {
        let decls = [
            UsageLimitSnapshot::decl(),
            UsageWindow::decl(),
            UsageScopedWindow::decl(),
            UsageVendorState::decl(),
            UsageStateDetail::decl(),
        ];
        for decl in &decls {
            assert!(!decl.contains("bigint"), "{decl}");
        }
        let snap = UsageLimitSnapshot::decl();
        assert!(snap.contains("revision: number,"), "{snap}");
        // `served` lives only inside the daemon — the wire shape must have neither the field nor a type reference.
        assert!(
            !snap.contains("served") && !snap.contains("UsageServed"),
            "{snap}"
        );
        let window = UsageWindow::decl();
        // The source of a value (pickup·active query) is not visible to the user — the wire window must have no field for it.
        assert!(!window.contains("source"), "{window}");
        assert!(window.contains("resets_at: number | null"), "{window}");
        assert!(window.contains("age_secs: number,"), "{window}");
        assert_eq!(
            UsageStateDetail::inline(),
            "{ kind: string, code: number | null, upstream: string | null, }"
        );
        // The states are measured in full — a text (`string`) field is allowed only as `UsageStateDetail` and appears here only by name.
        // If a bare `string` field sneaks into a state variant, this breaks.
        assert_eq!(
            UsageVendorState::inline(),
            concat!(
                r#"{ "kind": "Ready" } | "#,
                r#"{ "kind": "NotInstalled", detail: UsageStateDetail | null, } | "#,
                r#"{ "kind": "NeedsLogin", detail: UsageStateDetail | null, } | "#,
                r#"{ "kind": "Unavailable", detail: UsageStateDetail | null, } | "#,
                r#"{ "kind": "Failed", next_attempt_in_secs: number, "#,
                r#"detail: UsageStateDetail | null, } | "#,
                r#"{ "kind": "Rejected", retry_in_secs: number, detail: UsageStateDetail | null, }"#,
            )
        );
    }

    /// The runtime snapshot's TS shape uses `number` for its counts, as the usage sheet does.
    // ADR-0469
    #[test]
    fn runtime_ts_shapes_use_number_for_every_count() {
        for decl in [
            RuntimeSnapshot::decl(),
            RuntimeEntry::decl(),
            RuntimeAdapterEntry::decl(),
        ] {
            assert!(!decl.contains("bigint"), "{decl}");
        }
        assert!(RuntimeSnapshot::decl().contains("revision: number,"));
        let entry = RuntimeEntry::decl();
        assert!(entry.contains("bytes: number | null"), "{entry}");
        assert!(entry.contains("total: number | null"), "{entry}");
    }

    /// The state travels as a bare word and the fields it does not name as `null`.
    // ADR-0469
    #[test]
    fn a_runtime_entry_is_a_word_and_nullable_fields() {
        let entry = RuntimeEntry {
            state: RuntimeState::Failed,
            reason: Some("HTTP status 404".to_owned()),
            url: Some("https://nodejs.org".to_owned()),
            path: None,
            bytes: None,
            total: None,
        };
        let json = serde_json::to_string(&entry).unwrap();
        assert_eq!(
            json,
            r#"{"state":"Failed","reason":"HTTP status 404","url":"https://nodejs.org","path":null,"bytes":null,"total":null}"#
        );
        assert_eq!(serde_json::from_str::<RuntimeEntry>(&json).unwrap(), entry);
    }
}
