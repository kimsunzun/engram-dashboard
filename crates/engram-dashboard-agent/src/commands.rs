//! `agent.*` commands — live next to the code that works with **declaration and body as one set** (`AgentManager`) (ADR-0155).
//!
//! ★This table is the real entry of the control verbs — **three** surfaces★: the CLI's `/control/agent` route (finds `{verb}` as
//!   `agent.<verb>`), its full-name route `/control/call` (`engram <name> …`) and the envelope the client issues on the command bus.
//!   All pass through the daemon's one common entry (daemon `control/commands.rs`), so this module's return shapes, error codes and
//!   notification counts are exactly the response of `engram agent …` / `engram <name> …` and the answer the LLM receives on the bus.
//! ★Hosted by the daemon, declared by the core★ (ADR-0029 + TRD §2-3).
//!
//! ★`usage.*` (the two usage-limit verbs) are declared here too — their bodies are not★: this crate produces the vocabulary
//!   (the harness-id `harness` field · row types), so the declaration lives here (ADR-0155 decision 1) and the daemon's usage service plugs the real
//!   thing in through [`UsageCommandHost`] (TRD S21 usage-limit-slot §3 #18).
//!
//! ★`library.*`, `preset.*` and the agent-preset commands are declared here too — their bodies are asset-library's★: this
//!   crate owns the command vocabulary (ADR-0155 decision 1 · ADR-0311); the handlers and the third port,
//!   [`LibraryCommandHost`], are in `library_commands/` (one `declare_commands!` block per module, so the
//!   declarations stay in this block). `agent.new`'s `presets` are judged through that port too. `library.emptyTrash` is
//!   declared in the same block but is shell only ([`SHELL_ONLY`]): the daemon's entrance refuses it to every control route
//!   and the control route's list omits it (ADR-0419).
//!
//! ★`terminal.*` is declared here too, with its handlers, and is not in [`make_table`]★ — why: `commands/terminals.rs` (ADR-0603).
//!
//! Entry points: [`make_table`](fn.make_table.html) (assembly) · [`AgentCommandHost`](trait.AgentCommandHost.html) (injection seam) ·
//!   [`UsageCommandHost`](trait.UsageCommandHost.html) (usage port) · [`LibraryCommandHost`] (library port) ·
//!   [`RuntimeStatusHost`] (the runtime store's port of `runtime.status`, ADR-0469).

use engram_dashboard_command::declare_commands;

pub use crate::library_commands::{LibraryCommandHost, PresetSection};

mod args;
mod harness_choice;
mod host;
mod launch_reply;
mod new_agent;
mod resolve;
mod roster_edits;
mod roster_queries;
mod runtime_status;
mod spawn;
mod store_errors;
mod table;
mod terminals;
mod turn_input;
mod usage_limits;

pub(crate) use args::{reject_blanks, Blank};
pub use harness_choice::{create_mode, NEW_AGENT_OUTPUT_FORMAT};
pub use host::{AgentCommandHost, AgentRosterRow, RosterChanged, StartedAgent};
pub use launch_reply::{launch_notice_row, LAUNCH_REFUSAL};
pub use new_agent::new_agent_preset_row;
pub(crate) use resolve::resolve;
pub use resolve::{resolve_in, ResolvedAgent};
pub use roster_edits::{WORKSPACE_CHANGING, WORKSPACE_LOCKED, WORKSPACE_NOT_FOUND};
pub use runtime_status::{runtime_status_ok, NoRuntime, RuntimeStatusHost};
pub use spawn::{
    create_and_start, created_but_not_started, CreateRefused, Created, JudgedPresets, NewAgent,
    NewAgentAttach, NewLaunch, MISSING_HARNESS,
};
pub(crate) use store_errors::store_refusal;
pub use store_errors::{store_command_error, store_error_reason};
pub use table::make_table;
pub use terminals::terminal_table;
pub use usage_limits::{usage_vendor_of, UsageCommandHost};

// ★Success responses are flat (user decision 2026-08-13)★: each command declares its return, so there is no reason to wrap one more
//   layer `{"agent":{…}}`.
// A new name must not be spelled like one a shell or webview registers (`src-tauri/src/bus/mod.rs`, webview `help` ids): the
//   daemon then bounces that client's whole registration (`refuse_names_i_answer`), leaving it 0 commands on every reconnect (ADR-0270).
declare_commands! {
    // v13: `terminal.list` · `terminal.close` added and `agent.newProgram` removed (ADR-0603) — a plain shell is no agent any more; the command
    //   never shipped in a `v*` tag.
    // v12: `library.deletePlan` added (ADR-0581). The same unreleased generation: the answers of `library.move` · `rename` ·
    //   `delete` gain `detached_exact` and `unfixed`, and `detached` of a move or rename names the marker files, no longer
    //   their folders.
    // v11: the mode arguments of `agent.new` · `agent.spawn` · `preset.previewFolder` also take `Chat`, `harness.list`'s word for
    //   `StreamJson` (T-290).
    // v10: harness ids (ADR-0441) — the `backend` of `agent.new` and `usage.*` became a harness id string (any case, trimmed;
    //   an unknown id keeps the old refusal wording), `agent.spawn` gained it (required with `cwd` — ADR-0448) and the mode
    //   for `cwd`, `agent.newProgram` was added, and `harness.list` rows gained `source` · `selectable` · `selectable_why`
    //   with `plugin` · `folder` optional. The same unreleased generation renames the LLM surface (ADR-0448, no alias):
    //   `backend` → `harness` and `output_format` → `mode` in every argument and reply field, `preset.setBackend` →
    //   `preset.setHarness`, `preset.backendTags` → `preset.harnessTags`, and the codes `backend-tag-*` → `harness-tag-*`.
    // v9 (2026-11-01): the old presets (working-folder bookmarks) were removed — `agent.new` lost its `preset` field
    //   and `cwd` became required (`NOT_FOUND` left its advertised errors), and the `agent.list` answer lost
    //   `store.presets` (TRD S25-preset-library §5-2 1). The same unreleased generation: the `agent.spawn` answer
    //   gains `notices` (TRD S25 step 16), and with `cwd` a launch blocked before the add answers `CONFLICT` with
    //   nothing created (TRD S25 step 20 — the `agent.spawn` summary). Also: `agent.spawn` is declared with the launch
    //   deadline class (ADR-0369 — the schema entry gains `"deadline":"Launch"`). The nine `library.*`, the eight
    //   `preset.*` and the four agent-preset commands come in this generation too, as do `agent.setWorkspace` and
    //   `agent.duplicate`, and `agent.new` gains `presets`, `root_generation` and the answer's `skipped` (ADR-0386).
    //   Library mounts (ADR-0400 decision 20) land in it too: `library.list` lost its `builtins` argument and the
    //   answer's `builtins` rows (the built-in mount is listed as a mount), and every preset view (`preset.get`
    //   and the preset edits' answers) gains `notices`. Then the mount commands: `library.status` answers `mounts` (its
    //   `root`, `root_setting`, `state` and `state_why` left), `library.addMount` · `removeMount` · `relocateMount` are
    //   added and `library.setRoot` is removed (ADR-0400 decision 7), and `preset.reorder`'s `section` became a
    //   lowercase word (ADR-0400 decision 22). `library.renameMount` is added in it too (ADR-0400 decision 12). So are
    //   the file and trash commands `library.move` · `rename` · `copy` · `delete` · `listTrash` · `restore`, the five
    //   writes with the launch deadline class (ADR-0419), and `library.emptyTrash`, shell only (`SHELL_ONLY`) and with
    //   the launch deadline class too. Hook components (ADR-0420) land in it as well: `LibraryKind` gains `Hook` ·
    //   `HookFile`, `library.folders` rows gain `hook`, every preset view gains `hooks`, `preset.save` /
    //   `preset.check` take an optional `hooks` and `preset.reorder` the section word `hooks`. The read
    //   `library.referenceGraph` is added in it too (ADR-0427), its answer naming the narrowed-to node in `focus`. So is
    //   `harness.list` (ADR-0439).
    // v10 (2026-12-10, S25 screen-stage server additions): the built-in mount is named `built-in` (ADR-0489 — the
    //   summaries name it), `LibraryNewFileKind` gains `Hook` and `library.status` rows gain `writable`. The detail
    //   reads land in it too (ADR-0492): `library.read` gains `text` and its answer `text` · `open`, and
    //   `library.skillMembers` · `library.skillMember` are added. So does "Preset attached to new agents" (ADR-0490):
    //   `agent.newAgentPreset` · `agent.setNewAgentPreset` are added, `agent.spawn` takes `presets` and answers
    //   `attached` · `skipped`, and `agent.new`'s `presets` became exactly what is attached. And the roster reads
    //   `agent.rosterSummary` · `agent.launchBlocks` and the tag list `preset.harnessTags`; `library.read` answers
    //   `new_agent_preset`, and the move, rename, relink, delete and mount-rename answers carry it when they changed it.
    //   And the screen's acknowledgement `agent.noticesShown` (ADR-0491). And the editable built-in (ADR-0515 · ADR-0520):
    //   `library.restoreDefault` · `library.restoreDeletedDefaults` are added, `library.list` / `library.read` rows gain
    //   `default_state` and `library.status` rows `deleted_defaults`.
    //   The agent harness plugin branch (S52) lands in v10 too: `agent.newProgram` (ADR-0441), `runtime.status`
    //   (ADR-0469) and the preparing launch's words (ADR-0475): the `agent.list` state `preparing` and the row's
    //   `failed`, and the `agent.spawn` answer's `runtime`.
    // v8: `agent.resolve` added (ADR-0307 · TRD S28 §6).
    // v7: the answer of `agent.list` gained `store` — the state of the two registry stores (agents · presets) (ADR-0291 R17 · D6).
    // v6: `agent.interrupt` (ADR-0237) · `usage.get`·`usage.refresh` (TRD S21 usage-limit-slot §1-6) added; two branches each raised it to
    //   6 and v6 never shipped, so they merged into one generation.
    // v5: `agent.listQueuedInputs`·`agent.cancelQueuedInput` added (ADR-0231).
    // v4: the `backend` vocabulary of `agent.new` went from `Claude` alone → `Claude`·`Codex` (ADR-0219). No names or fields grew but
    //   **the set of words that field accepts** changed, and the generated output carries it
    //   (`"backend":{"enum":[…]}` of `bindings/commands.schema.json`); without raising it, a build that creates codex and one that refuses
    //   it would report the same generation.
    //   ★The generation is raised when the declaration changes, not only when names grow.★
    // v3: the `backend` of `agent.new` went from optional → required — a breaking change removing the silent claude default (reason: that
    //   field's doc). This number is diagnostic; the receiving side does not refuse by it
    //   (the RegisterCommands branch of `connection_core`).
    catalog_version: 13;

    /// One row of the roster. `state` = `live` | `sleeping` | `preparing` (waiting for its runtime adapter before it starts — not
    /// live: mail waits, input is refused).
    struct AgentRow {
        id: String,
        name: String,
        state: String,
        cwd: String,
        parent: Option<String>,
        /// A sleeping agent whose last start failed while it prepared: why — start it again to retry. `null` otherwise.
        failed: Option<String>,
    }

    /// The runtime adapter a preparing agent waits for, read from the runtime store when the answer is made.
    struct SpawnRuntimeRow {
        /// The plugin id.
        plugin: String,
        /// Its key in that plugin's runtime lock.
        adapter: String,
        /// The store's revision at the answer (`runtime.status` answers the same number).
        revision: u64,
        state: RuntimeStateWord,
    }

    /// One line of the `agent.resolve` answer — the agent one requested word pointed at.
    struct ResolvedAgentRow {
        /// The word carried in the request, as is.
        target: String,
        id: String,
        /// The current roster name.
        name: String,
        /// The same decision as `state` being `live` in `agent.list`.
        live: bool,
    }

    // ── Roster store state (`store` of `agent.list` — ADR-0291 R17 · D6) ─────────────────────────────────────
    // ★A macro enum is only a string enumeration, so the store state (the tag enum `profile::StoreStatus` carrying a reason) is spread
    //   into a word + optional fields★ — same shape as the usage rows.

    /// The state of one store file — `Writable` (writable) | `ReadOnly` (the daemon did not accept that file when it started — the roster is
    /// empty, and for this whole run requests changing the roster are `CONFLICT` (`NOT_FOUND` if there is no entry to point at). It clears only by fixing
    /// or replacing the file and then restarting the daemon) |
    /// `Refusing` (the last save was refused — the next change decides again and it clears if accepted. If the file was fixed in the meantime,
    /// this value is stale).
    enum StoreStateWord {
        Writable,
        ReadOnly,
        Refusing,
    }

    /// The reason the store does not accept — `Newer` (a file written by a newer edition than this daemon) | `Unreadable` (the file could not be read — lock ·
    /// permission etc.).
    enum StoreRefusalWord {
        Newer,
        Unreadable,
    }

    /// The state row of one store file.
    struct StoreStatusRow {
        state: StoreStateWord,
        /// The reason for `ReadOnly` · `Refusing` — `null` if `Writable`.
        reason: Option<StoreRefusalWord>,
        /// For `Newer`, the edition number that file wrote — otherwise `null`.
        file_version: Option<u64>,
    }

    /// The roster store — `agents` (the profile file `agent-profiles.json` · agent roster).
    struct RosterStoreRow {
        agents: StoreStatusRow,
    }

    /// The output format (= render mode) of the new agent — fixed at creation and immutable afterwards (ADR-0044/0078).
    ///
    /// `Terminal` = PTY interactive (xterm render) · `StreamJson` = headless NDJSON stream.
    /// The vocabulary must be the same as the core `profile::AgentOutputFormat` **in both variants and wire notation** — ★since the rename (ADR-0194)
    /// this declaration vocabulary and the core enum **use the same name**★. When pointing at it, write it with the path (the bare name
    /// points at this declaration within this file — that is why the import above puts an alias on the core side). If they diverge, the frontend allowlist
    /// (`coerceOutputFormat`) and this entry read the same word differently. The place where the compiler, not prose, keeps that match
    /// is `tests::the_declared_vocabularies_are_pinned_to_the_core_ones`.
    enum AgentOutputFormat {
        Terminal,
        StreamJson,
    }

    /// A mode as an argument takes it — `Terminal` | `StreamJson`, and `Chat`, the word `harness.list` lists in `modes` for
    /// `StreamJson`. Answers and the stored launch carry `StreamJson` only.
    // ADR-0194
    enum AgentModeWord {
        Terminal,
        StreamJson,
        Chat,
    }

    /// The two fields of a pending-cancel entry — the registry's reduced state as is (both are needed to re-reduce later events on top of the snapshot).
    struct QueuedInputCancel {
        /// The response to our cancel request — `none` (none yet) | `not_removed` (it answered it did not remove it, or the request failed).
        answer: String,
        /// The vendor close of that id has already been seen.
        vendor_closed: bool,
    }

    /// One line of the waiting list.
    struct QueuedInputRow {
        /// The input id — used as is as the `input_id` of `agent.cancelQueuedInput`.
        id: String,
        text: String,
        /// `queued` | `sent` (the link handed it over and waits for the echo) | `unconfirmed` (the link handed it over but it is unknown whether it was accepted —
        /// mail waits for that outcome · ★no harness emits it today★ — ADR-0235) | `cancelling` (pending cancel — stays on the list until
        /// the outcome happens).
        state: String,
        /// Carried only on `cancelling` rows — otherwise `null`.
        cancel: Option<QueuedInputCancel>,
    }

    /// The load state of an agent harness — `Loading` | `Ready` | `Error` | `Disabled` (`harness.list`).
    enum HarnessStateWord {
        Loading,
        Ready,
        Error,
        Disabled,
    }

    /// Where a harness comes from — `Builtin` (shipped with the daemon) | `Plugin` (a scanned plugin folder).
    enum HarnessSourceWord {
        Builtin,
        Plugin,
    }

    /// One row of `harness.list`.
    struct HarnessRow {
        id: String,
        name: String,
        source: HarnessSourceWord,
        /// Whether a create may pick it now; `selectable_why` says why not.
        selectable: bool,
        selectable_why: Option<String>,
        /// The modes it can launch in now (`terminal` · `chat`) — empty for a diagnostic row.
        modes: Vec<String>,
        /// The plugin module that carries it — `null` for a built-in harness.
        plugin: Option<String>,
        /// The plugin folder — `null` for a built-in harness.
        folder: Option<String>,
        state: HarnessStateWord,
        /// Why the harness is `Error` or `Disabled` — otherwise `null`.
        error: Option<String>,
        /// The icon as a `data:` URI — only when the request asked for `icons`.
        icon: Option<String>,
    }

    // ── Plugin runtime (`runtime.status` — ADR-0469) ──────────────────────────────────────────────────
    // A macro enum is only a string enumeration, so the store's state (a tag enum carrying fields) is spread into a word +
    //   optional fields, as `usage.*` does — the same shape as the wire's `RuntimeEntry`, which the daemon pushes.

    /// Where a runtime entry stands. Terminal: `Ready` · `Override` (usable), `Failed` · `Unavailable` (not).
    enum RuntimeStateWord {
        Unavailable,
        Queued,
        Downloading,
        Verifying,
        Unpacking,
        Installing,
        Ready,
        Override,
        Failed,
    }

    /// One runtime entry — the fields its `state` does not name are `null`.
    struct RuntimeEntryRow {
        state: RuntimeStateWord,
        /// `Unavailable` · `Failed`: why.
        reason: Option<String>,
        /// `Failed`: the origin (`scheme://host[:port]`) of the download that failed.
        url: Option<String>,
        /// `Ready` · `Override`: the installed folder.
        path: Option<String>,
        /// `Downloading`: the bytes so far.
        bytes: Option<u64>,
        /// `Downloading`: the announced length, when the server gave one.
        total: Option<u64>,
    }

    /// One adapter a plugin demands.
    struct RuntimeAdapterRow {
        /// The plugin id.
        plugin: String,
        /// Its key in that plugin's runtime lock.
        adapter: String,
        entry: RuntimeEntryRow,
    }

    // ── Usage limits (`usage.*` — TRD S21 usage-limit-slot §1-6) ──────────────────────────────────────
    // ★A macro enum is only a string enumeration, so the wire state (a tag enum carrying fields) is spread into a word + optional fields★
    //   — words map 1:1 to the six wire states, fields are carried only in that state (`UsageVendorRow`).

    // ── Plain terminals (`terminal.*` — ADR-0603) ─────────────────────────────────────────────────────────

    /// The shell a terminal runs — `PowerShell` | `Cmd` (Command Prompt).
    enum TerminalShellWord {
        PowerShell,
        Cmd,
    }

    /// Where a terminal stands — `Running` | `Ended` (its program ended with an error; the last screen is kept) | `Failed` (it could not be
    /// started) | `Stored` (not started yet: just opened, or known from before the daemon was restarted; its shell starts when a slot shows it).
    enum TerminalStateWord {
        Running,
        Ended,
        Failed,
        Stored,
    }

    /// One open terminal.
    struct TerminalListRow {
        id: String,
        shell: TerminalShellWord,
        /// The folder it was opened in, whatever `cd` did since.
        cwd: String,
        /// Unix time in ms; for one kept over a daemon restart the time that daemon started.
        #[ts_number]
        opened_at: u64,
        state: TerminalStateWord,
        /// `Ended`: the program's exit code, `null` when it could not be read — otherwise `null`.
        exit_code: Option<i32>,
        /// `Failed`: why — otherwise `null`.
        reason: Option<String>,
    }

    /// The kind of usage window — `FiveHour` (5 hours) · `Weekly` (weekly) · `ModelWeekly` (per-model weekly — `label` is its name).
    enum UsageWindowWord {
        FiveHour,
        Weekly,
        ModelWeekly,
    }

    /// One usage limit window.
    struct UsageWindowRow {
        window: UsageWindowWord,
        /// Carried only for `ModelWeekly` (the display name the vendor gave) — otherwise `null`.
        label: Option<String>,
        /// Percentage 0–100 of the amount **used** (not the amount left). `null` = unknown — not 0.
        used_pct: Option<f64>,
        /// The amount left — the same `floor(clamp(100 − used_pct, 0, 100))` as the screen. `null` if `used_pct` is `null`.
        left_pct: Option<u64>,
        /// Reset time, epoch seconds — the only absolute time of this row.
        resets_at: Option<u64>,
        /// Seconds elapsed since this value was observed (as of the moment of answering).
        age_secs: u64,
        /// The daemon confirmed the reset has passed — the value is that of the previous window.
        expired: bool,
    }

    /// Whether the answer came from the query this request waited for — a word moving daemon `usage_service::UsageServed` as is.
    enum UsageServedWord {
        /// A value fetched by the successful query this request waited for (or a query after it).
        Fresh,
        /// No new value was received during this request (no query · failure · wait cap exceeded) — it is the value held.
        Cached,
    }

    /// The state of the vendor query — 1:1 with the six wire `UsageVendorState` (the fields are spread by [`UsageVendorRow`]).
    enum UsageStateWord {
        Ready,
        NotInstalled,
        NeedsLogin,
        Unavailable,
        Failed,
        Rejected,
    }

    /// A launch notice (`agent.spawn`) — something the launch left out, on purpose or because it was not found
    /// (`missing-item-skipped`, `library-unavailable-skipped`). Not a refusal: the launch went ahead.
    struct LaunchNoticeRow {
        /// Fixed notice code.
        code: String,
        /// The code's arguments (keys depend on `code`).
        args: Json,
        /// Line in the file it names, or `null`.
        line: Option<u32>,
        /// The notice as one readable line.
        text: String,
    }

    // ── Library (`library.*` — ADR-0386) ──────────────────────────────────────────────────────────────
    // Every row is typed; `Json` holds only `args`, whose keys depend on `code`. The bodies are asset-library's,
    //   reached through `library_commands::LibraryCommandHost`.

    /// The kind of a library item — `SkillFile` is a skill folder's `SKILL.md`: it stands in for its skill, is listed
    /// inside the skill folder, and `kinds` matches it only by `SkillFile`, never by `Skill`. `Hook` is a folder
    /// holding a `hooks.json` (and no `SKILL.md`); `HookFile` is that `hooks.json`, matched only by `HookFile` in
    /// the same way.
    // ADR-0420
    enum LibraryKind {
        Instruction,
        Skill,
        SkillFile,
        Hook,
        HookFile,
        Settings,
        Preset,
    }

    /// What `library.newFile` makes — `Markdown` (an instruction, `.md`) | `Settings` | `Preset` (`.yaml`) | `Hook` (a
    /// hook's `hooks.json`).
    enum LibraryNewFileKind {
        Markdown,
        Settings,
        Preset,
        Hook,
    }

    /// A reason — a fixed code, its arguments and the line in the file it names.
    struct ReasonRow {
        code: String,
        /// The code's arguments (keys depend on `code`).
        args: Json,
        line: Option<u32>,
    }

    /// One library item.
    struct ListRow {
        /// Library path, starting with its mount's name (a skill or a hook: its folder).
        path: String,
        /// `null` = a broken file that claims no preset or settings kind (its reason is in `state`), or the one row of
        /// a folder behind a link.
        kind: Option<LibraryKind>,
        /// A skill's name; a hook's folder name; every other item's file name.
        name: String,
        /// Why it does not read — a broken file, a settings field refusal, a path through a link. `null` = it reads.
        state: Option<ReasonRow>,
        /// Presets that reach it plus agents that attach it — for the default preset (`built-in/presets/default.yaml`)
        /// the agents whose Default slot is on too.
        references: u32,
        /// An instruction's excerpt, a skill's description, the `description` of a hook's `hooks.json` or of a preset
        /// or settings file; else empty.
        description: String,
        /// A built-in item beside its shipped original: `edited` (it differs — `library.restoreDefault` brings the
        /// original back) | `same`; `null` = no shipped original (a user mount's item, or one Engram does not ship).
        default_state: Option<String>,
    }

    /// A library file's text as a detail read answers it (ADR-0492).
    struct FileTextRow {
        /// The file's whole size in bytes, held at 2^53 − 1 (`Number.MAX_SAFE_INTEGER`) when it is larger, so a JSON
        /// number holds it exactly.
        #[ts_number]
        size: u64,
        /// Its text, at most 64 KB; `null` = not text (not valid UTF-8, or holding a NUL byte — judged over the whole
        /// file, or over its first 16 MB when it is longer) — then only `size` is answered.
        text: Option<String>,
        /// `text` stops at the 64 KB cut.
        truncated: bool,
        /// `text` is answered and was checked over the file's first 16 MB only — the file goes on past them. `false`
        /// whenever `text` is `null`, a file longer than 16 MB found not text included.
        checked_to_cap: bool,
        /// Why these bytes do not read as the item's kind (a broken preset or settings file, a hook's shape refusal) —
        /// its `line` counts in `text`, and is null when the failing line lies past the cut (`problem_past_cut`).
        problem: Option<ReasonRow>,
        /// The failing line lies past the 64 KB cut, so no line of `text` is marked.
        problem_past_cut: bool,
    }

    /// Where an OS open or reveal of a library file may go — the app checks it again right before the OS call
    /// (ADR-0492).
    struct OpenTargetRow {
        /// The mount's name.
        mount: String,
        /// The mount's folder as registered (not canonicalized).
        mount_root: String,
        /// The file's path inside the mount, `/`-separated.
        rel: String,
        /// The file's canonical path (`std::fs::canonicalize`'s form — on Windows `\\?\`-prefixed), checked to lie under
        /// the canonical mount folder and to be named there as `rel`. It is the equality key: the app's re-check compares
        /// its own resolution with it in this form, then hands the OS a simplified spelling (or, when none exists,
        /// reveals the folder instead).
        target: String,
    }

    /// One file of a skill folder.
    struct SkillMemberRow {
        name: String,
        /// Library path, starting with its mount's name.
        path: String,
        /// Bytes, held at 2^53 − 1 (`Number.MAX_SAFE_INTEGER`) when larger, so a JSON number holds it exactly; `null` =
        /// it could not be read.
        #[ts_number]
        size: Option<u64>,
        /// The library holds an item at this path (`library.read` answers it).
        item: bool,
    }

    /// A plain subfolder line of `library.list`.
    struct ListFolderRow {
        path: String,
        name: String,
        /// A mount (a row of the library's top): `ok` | `missing` | `unreadable`, as last seen (no fresh check);
        /// `null` = a folder inside a mount. The built-in mount `built-in` is judged by its folder as any mount is.
        state: Option<String>,
        /// Why a mount's `state` is not `ok`.
        state_why: Option<String>,
    }

    /// One folder of `library.folders`.
    struct LibraryFolderRow {
        path: String,
        name: String,
        /// A skill folder (it holds a `SKILL.md`).
        skill: bool,
        /// A hook folder (it holds a `hooks.json` and no `SKILL.md`).
        // ADR-0420
        hook: bool,
        /// A mount (a top folder): `ok` | `missing` | `unreadable`, as last seen (no fresh check); `null` = a folder
        /// inside a mount. The built-in mount `built-in` is judged by its folder as any mount is.
        state: Option<String>,
        /// Why a mount's `state` is not `ok`.
        state_why: Option<String>,
    }

    /// A mount a whole-library answer left out because it cannot be read — the built-in mount `built-in` as any mount.
    struct UnavailableMountRow {
        mount: String,
        /// `missing` | `unreadable`.
        state: String,
        why: String,
    }

    /// A reason tied to one library path.
    struct PathReasonRow {
        path: String,
        code: String,
        /// The code's arguments (keys depend on `code`).
        args: Json,
        line: Option<u32>,
    }

    /// Where a refresh could not read — `path` `null` = the folder asked for could not be scanned at all (in no mount,
    /// in the built-in mount, or a dot or temp name); items already read are kept.
    struct RefreshErrorRow {
        path: Option<String>,
        why: String,
    }

    /// An agent that refers to a library item.
    struct AgentRefRow {
        id: String,
        name: String,
    }

    /// What a node of `library.referenceGraph` is. `Missing` = a reference to no item; `Unknown` = a file that claims
    /// no kind (a broken file, a skill's or hook's marker file named on its own) or an item of a mount that cannot be
    /// read and is not known.
    // ADR-0427
    enum GraphNodeKind {
        Agent,
        Preset,
        Instruction,
        Skill,
        Hook,
        Settings,
        Folder,
        Missing,
        Unknown,
    }

    /// One node of `library.referenceGraph`. A field at its default is left out of the reply.
    // ADR-0427
    struct GraphNodeRow {
        /// A library path (a skill or a hook: its folder); `agent:<id>` for an agent; an
        /// absolute folder for a folder entry (one that is not absolute: `<preset path>#folder:<index>:<text>`);
        /// `agent:<id>#preset:<index>:<raw>` for an attached path that is no library path;
        /// `<preset path>#<list>:<index>:<raw>` (`list` one of `preset` · `instruction` · `skill` · `hook` ·
        /// `settings` · `folder`) for a preset entry that cannot be read, `raw` its path when it has one.
        id: String,
        kind: GraphNodeKind,
        /// The file or folder name — the last part of its path (`built-in/settings/default.yaml` → `default.yaml`); an
        /// agent's name.
        name: String,
        /// The mount it lies in; left out for an agent, a folder entry and a spelling that is no library path.
        mount: Option<String>,
        /// `true` = a path in the built-in mount (`built-in/…`).
        builtin: Option<bool>,
        /// The content revision of its file (a skill or a hook: of the files in its folder) — it changes when the
        /// file does.
        rev: Option<String>,
        /// Its file's own error, or its mount's state when that mount cannot be read (`library-unavailable`).
        problem: Option<ReasonRow>,
        /// `true` = an agent or a preset refers to it.
        used: Option<bool>,
    }

    /// One edge of `library.referenceGraph`: `from` refers to `to`.
    // ADR-0427
    struct GraphEdgeRow {
        from: String,
        to: String,
        /// `attach` · `default` (the Default slot) · `nest` · `item` · `folder`.
        via: String,
        /// The preset entry's harness tag; left out when the entry is common.
        harness: Option<String>,
        /// What the launch check says of this reference: `not-found` · `wrong-kind` · `preset-cycle` ·
        /// `folder-path-relative` · `item-path-invalid`, or else the preset entry's own
        /// line problem (`harness-tag-not-allowed` · `item-shape-invalid` · …).
        problem: Option<ReasonRow>,
    }

    /// One old → new pair a relink re-pointed.
    struct RelinkPairRow {
        from: String,
        to: String,
    }

    /// Why a relink stopped after it had written something — the refusal it met, as a refusal would carry it.
    struct RelinkStopRow {
        /// The preset file whose read or write failed; `null` = the agents' rewrite failed.
        path: Option<String>,
        code: String,
        /// The code's arguments (keys depend on `code`).
        args: Json,
        /// The refusal as one readable line.
        message: String,
    }

    /// What a reference fix that stopped part-way left as it was, besides the preset file its `stopped` names: all of it
    /// still names the old or deleted path.
    struct UnfixedRow {
        /// The preset files it did not get to.
        presets: Vec<String>,
        /// The agents it did not change.
        agents: Vec<AgentRefRow>,
        /// "Preset attached to new agents" is among them.
        new_agent_preset: bool,
    }

    // ── Files and trash (`library.move` … `library.restore` — ADR-0419) ──────────────────────────────────────
    // ADR-0409
    // ADR-0419
    // One flat row per given path or trash row, in the order given: `status` = `done` | `skipped` | `conflict` |
    //   `failed`. `done` fills the row's result fields; every other status fills `code` and `args` — the reason as the
    //   service built it (a skip's code from `host.rs`), so a staging a copy left is named inside `args`.

    /// How a move or copy answers a name taken at its destination — the entry there goes into its mount's trash and the
    /// item takes the name | the item stays where it is | the item takes the next free `name (2)`, `name (3)` … name.
    enum LibraryOnConflict {
        Overwrite,
        Skip,
        KeepBoth,
    }

    /// A row of a mount's trash: its mount, its bundle, and its path inside the mount (as `library.listTrash` lists it).
    struct TrashAddressRow {
        mount: String,
        bundle: String,
        path: String,
    }

    /// One given path of a move or rename.
    struct MoveItemRow {
        /// As given.
        path: String,
        /// `done` | `skipped` | `conflict` | `failed`.
        status: String,
        /// `done`: the library path it is at now (a merged folder: the folder it merged into); else `null`.
        to: Option<String>,
        /// `done`: the entries an overwrite moved into their mount's trash, in move order; else empty.
        trashed: Vec<TrashAddressRow>,
        /// `done` across volumes: the trash row its original went to, in its own mount's trash; else `null`.
        original: Option<TrashAddressRow>,
        /// `done`, a merge: the entries left where they were, each with why; else empty.
        left: Vec<PathReasonRow>,
        /// Not `done`: the reason's code (a skip: `inside-given-folder` · `in-place` · `name-exists` ·
        /// `name-taken-during-copy`); `done`: `null`.
        code: Option<String>,
        /// The code's arguments (keys depend on `code`); `null` when `done`.
        args: Json,
    }

    /// One old → new pair a move's references followed. Apply the pairs in order: each maps what the pairs before it
    /// made of a path.
    struct MovePairRow {
        from: String,
        to: String,
        /// Only `from` itself maps, nothing below it (a merge's emptied source folder).
        exact: bool,
    }

    /// A git working tree the written or skipped preset files lie in, once per mount and tree.
    struct GitTreeRow {
        mount: String,
        /// `true` = in a git working tree · `false` = in none · `null` = could not be told.
        git: Option<bool>,
        /// The folder holding its `.git` when `git` is `true`; else `null`.
        top: Option<String>,
    }

    /// One given path of a copy.
    struct CopyItemRow {
        /// As given.
        path: String,
        /// `done` | `skipped` | `conflict` | `failed`.
        status: String,
        /// `done`: the library path of the copy; else `null`.
        to: Option<String>,
        /// `done`: the entry an overwrite moved into its mount's trash (none or one); else empty.
        trashed: Vec<TrashAddressRow>,
        /// Not `done`: the reason's code (a skip: `inside-given-folder` · `name-exists` · `name-taken-during-copy`);
        /// `done`: `null`.
        code: Option<String>,
        /// The code's arguments (keys depend on `code`); `null` when `done`.
        args: Json,
    }

    /// One given path of a delete.
    struct DeleteItemRow {
        /// As given.
        path: String,
        /// `done` | `skipped` | `failed`.
        status: String,
        /// `done`: the trash row it went to; else `null`.
        trashed: Option<TrashAddressRow>,
        /// Not `done`: the reason's code (a skip: `inside-given-folder`); `done`: `null`.
        code: Option<String>,
        /// The code's arguments (keys depend on `code`); `null` when `done`.
        args: Json,
    }

    /// One given path of a delete as `library.deletePlan` foresees it.
    // ADR-0581 decision 3
    struct DeletePlanItemRow {
        /// As given.
        path: String,
        /// `delete` | `skip` | `fail`.
        would: String,
        /// `skip` and `fail`: the code and args `library.delete` would answer this path with (a skip:
        /// `inside-given-folder`); `delete`: `null`.
        reason: Option<ReasonRow>,
        /// Who refers to what this path takes away — a preset deleted by the same call is not named; also on a `fail`
        /// because the path is not there. `null` = nothing does, or it was not judged: a `skip` (the folder's row counts
        /// it), or a path refused before (one no delete takes, a mount that cannot be read).
        plan: Option<DeletePlanRow>,
    }

    /// Who refers to what a delete takes away — the `plan` of a `delete-unconfirmed`, which leaves an empty line out
    /// where this one says it is empty.
    // ADR-0581 decision 3
    struct DeletePlanRow {
        /// The preset files listing a path that goes.
        presets: Vec<String>,
        /// The agents attaching a preset that goes.
        agents: Vec<AgentRefRow>,
        /// "Preset attached to new agents" names a preset that goes; `null` = it does not.
        new_agent_preset: Option<NewAgentPresetGoesRow>,
        /// The default preset goes: the agents whose Default slot is on. Never rewritten.
        default_slot: Vec<AgentRefRow>,
        /// The default preset goes while "Preset attached to new agents" is not set, so it keeps meaning that preset. Never
        /// rewritten.
        new_agent_preset_unset: bool,
        /// The other built-in files that go and stop working until they are back. Never rewritten.
        roles: Vec<BuiltInRoleRow>,
    }

    /// "Preset attached to new agents" naming a preset that a delete takes away.
    struct NewAgentPresetGoesRow {
        /// The preset it names.
        path: String,
        /// The preset it means after a delete with `detach_refs`.
        detach_resets_to: String,
    }

    /// A built-in file other features look up, and what it is to them.
    struct BuiltInRoleRow {
        /// `priming` | `default-settings`.
        role: String,
        path: String,
    }

    /// One given trash row of a restore.
    struct RestoreItemRow {
        mount: String,
        bundle: String,
        path: String,
        /// `done` | `conflict` | `failed`.
        status: String,
        /// `done`: the library path it is back at (with `keep_both`, maybe `name (2)` …); else `null`.
        to: Option<String>,
        /// Not `done`: the reason's code; `done`: `null`.
        code: Option<String>,
        /// The code's arguments (keys depend on `code`); `null` when `done`.
        args: Json,
    }

    /// Why part of a mount's trash was not listed or not touched — a reason code and its arguments.
    struct TrashProblemRow {
        code: String,
        /// The code's arguments (keys depend on `code`).
        args: Json,
    }

    /// One row of a trash bundle.
    struct TrashViewRow {
        /// Its path inside the bundle — the item's path in its mount.
        path: String,
        /// The library path a restore puts it back at.
        original: String,
        /// `root` (a deleted item the bundle's record names — a folder is one row) | `found` (a file, link or empty
        /// folder of a bundle with no readable record) | `other` (something else left in a bundle with a record).
        kind: String,
        /// `present` | `through_link` (a link lies on the way — left untouched) | `failed` (a check on the way
        /// failed — `why`).
        state: String,
        /// `present`: `file` | `folder` | `link`; else `null`.
        entry: Option<String>,
        /// `failed`: why; else `null`.
        why: Option<String>,
        /// A staging a failed or partial copy left (or a found temp name) — shown, never restorable.
        staging: bool,
        /// The library path a staging was meant for, when the record names it; else `null`.
        intended: Option<String>,
        /// `library.restore` can take it: not `other`, not a staging, `present`, and `original` holds no dot or
        /// temp name.
        restorable: bool,
    }

    /// One bundle of a mount's trash — what one operation deleted there.
    struct TrashBundleRow {
        bundle: String,
        /// When it was deleted, RFC 3339 UTC (`2026-11-23T08:15:00Z`).
        deleted_at: String,
        /// How its rows were found: `record` | `no_record` (its files and empty folders) | `record_unreadable` (the
        /// same; `why`) | `unchecked` (the bundle could not be checked — no rows; `trouble`).
        source: String,
        /// `record_unreadable`: why; else `null`.
        why: Option<String>,
        /// Why some rows may be missing (a listing inside the bundle failed), or why an `unchecked` bundle has none.
        trouble: Option<String>,
        /// By path.
        rows: Vec<TrashViewRow>,
    }

    /// One mount's trash.
    struct MountTrashRow {
        mount: String,
        /// Why its trash could not be listed (`bundles` is then empty): `trash-unusable` `{mount, why}` (its `.trash`
        /// is a link or not a folder) or `library-unavailable` `{mount, message}` (not read in time, or held as
        /// overlapping another mount); `null` = listed.
        problem: Option<TrashProblemRow>,
        /// By id (oldest first).
        bundles: Vec<TrashBundleRow>,
    }

    /// An empty-all address: one bundle of the trash view with the rows the view listed for it — a row it did not list
    /// stays.
    struct ListedBundleArg {
        mount: String,
        bundle: String,
        /// The rows' paths inside the bundle, as the view listed them.
        rows: Vec<String>,
    }

    /// One addressed trash row of an emptying.
    struct EmptiedRow {
        mount: String,
        bundle: String,
        path: String,
        /// `gone` (it was there and is no longer) | `remaining` (it is still there — a folder row may be partly
        /// emptied) | `not_found` (it was not there, or it is no row: a foreign bundle, a mount not registered, a path
        /// that is no row of the bundle).
        outcome: String,
        /// Not `gone`: why — `remaining`: `library-write-failed` (the OS error code in `args.os_error`),
        /// `path-through-link`, `inside-root`, `library-read-failed`, or why its bundle was not touched; `not_found`:
        /// `not-found`. `gone`: `null`.
        code: Option<String>,
        /// The code's arguments (keys depend on `code`); `null` when `gone`.
        args: Json,
    }

    /// One addressed bundle of an emptying.
    struct EmptiedBundleRow {
        mount: String,
        bundle: String,
        /// `gone` (its folder no longer exists) | `remaining` (its folder stays: rows that stayed, roots the view did not
        /// list, the record) | `not_found` (it was no bundle).
        outcome: String,
        /// Why nothing of it was touched: `library-unavailable` (its mount did not answer or went), `trash-unusable` or
        /// `library-read-failed`; `null` = it was handled.
        untouched: Option<TrashProblemRow>,
    }

    // ── Preset (`preset.*` — ADR-0386) ────────────────────────────────────────────────────────────────

    /// What `preset.check` also judges — one of the two.
    // ADR-0524 d5
    struct PresetCheckCandidates {
        /// `presets` | `skills` — every library item of that kind; the answer lists only the blocked ones.
        section: Option<String>,
        /// Library paths, at most 512 — the answer has one row per path, in order.
        paths: Option<Vec<String>>,
    }

    /// One candidate of `preset.check`.
    struct PresetCandidateRow {
        path: String,
        /// Its library kind; `null` = no item there.
        kind: Option<LibraryKind>,
        /// `preset-cycle` | `skill-name-conflict` = adding it to its kind's list is blocked; `null` = not blocked
        /// (always for a kind other than preset or skill).
        code: Option<String>,
        /// The code's arguments (`{path}` · `{name}`); `null` with no code.
        args: Json,
    }

    /// One entry of a preset list as `preset.save` / `preset.check` take it.
    struct PresetEntryArg {
        /// A library path.
        path: String,
        /// The harness id the entry is for (instructions, skills and hooks only); `null` = every harness.
        harness: Option<String>,
    }

    /// One entry of a preset list as the file holds it, in file order (a duplicate included).
    struct PresetEntryRow {
        path: String,
        /// `null` = every harness.
        harness: Option<String>,
        /// Its line in the file.
        line: u32,
        /// Why the entry does not read — `not-found` (also for an item in a mount that is not there),
        /// `library-unavailable` `{mount, message}` (its mount cannot be read — the item was not looked up),
        /// `path-through-link`, the item's broken reason, a settings file's first refusal or a hook's
        /// `hook-shape-invalid`, `wrong-kind`, `preset-cycle`; `null` = it reads. What an
        /// inner preset reaches is in `problems`.
        state: Option<ReasonRow>,
        /// A settings entry's top-level field names in file order (`kind` · `version` · `description` aside) — a backend's
        /// word names its settings (an agent of another backend loads nothing of those), and a name no backend knows is listed
        /// too; `null` = not a settings entry, or its file was not read.
        // ADR-0503 d5
        fields: Option<Vec<String>>,
    }

    // ADR-0341
    /// One folder entry of a preset — an absolute folder the harness loads natively (not a library item).
    struct FolderRow {
        /// The normalized path; a relative entry (a line problem) as the file spells it.
        path: String,
        /// Its line in the file; `null` = a folder of a `preset.check` draft.
        line: Option<u32>,
        /// `ok` | `missing` | `not_a_directory` | `unreadable`; `null` = not checked (a relative entry, or the library
        /// was unavailable).
        status: Option<String>,
        /// Why it is `unreadable` (the OS error, a timeout or a share not reachable); else `null`.
        status_why: Option<String>,
    }

    /// One item of a conflict and the presets it came through.
    struct ProblemItemRow {
        item: String,
        via: Vec<String>,
    }

    /// A problem of a preset's launch materials, with the absent keys as `null`. A launch leaves out the `missing`
    /// rows (and the `library_unavailable` row of a library mount that is not registered or not there) and refuses on
    /// the others — the rows `agent.spawn` puts in `args.reasons`. A `library_unavailable` row stands for the items of
    /// one mount: `args` = `{mount, message}`.
    // ADR-0387
    // ADR-0400 decision 19
    struct ProblemRow {
        /// `missing` | `broken` | `conflict` | `library_unavailable`.
        kind: String,
        /// The item (`missing` · `broken`); else `null`.
        item: Option<String>,
        /// The presets it came through, outermost first (`missing` · `broken`); else `null`.
        via: Option<Vec<String>>,
        /// Every item a conflict hits (`conflict`); else `null`.
        items: Option<Vec<ProblemItemRow>>,
        code: String,
        /// The code's arguments (keys depend on `code`).
        args: Json,
        line: Option<u32>,
    }

    /// A preset as `preset.get` shows it — every preset edit answers it after the change.
    struct PresetView {
        path: String,
        /// The preset file's edition — pass it as `base_rev` to `preset.reorder` / `preset.save`.
        rev: String,
        description: Option<String>,
        presets: Vec<PresetEntryRow>,
        instructions: Vec<PresetEntryRow>,
        skills: Vec<PresetEntryRow>,
        /// The hook components, in file order.
        // ADR-0420
        hooks: Vec<PresetEntryRow>,
        settings: Vec<PresetEntryRow>,
        /// The folder entries, normalized and deduplicated (first place kept).
        folders: Vec<FolderRow>,
        conflicts: Vec<ProblemRow>,
        /// Every other problem, inner presets' included.
        problems: Vec<ProblemRow>,
        /// What resolving it on its own tells — a well-known built-in path it reaches that cannot be used
        /// (`builtin-unavailable`).
        notices: Vec<LaunchNoticeRow>,
        /// How many agents attach it (the default preset: also the agents whose Default slot is on).
        agents: u32,
    }

    /// An item or folder an edit left out, and why.
    struct SkippedRow {
        /// As given.
        item: String,
        code: String,
        /// The code's arguments (keys depend on `code`).
        args: Json,
        line: Option<u32>,
    }

    /// One mount of `library.status`.
    struct MountStatusRow {
        name: String,
        /// The folder it maps to (the built-in `built-in`: its editable copy in the data folder).
        path: String,
        /// Its folder is the default place (saved as `default`).
        default: bool,
        /// The built-in mount `built-in` (it cannot be removed, renamed or relocated).
        builtin: bool,
        /// Library writes may go into it: `true` for every mount, the built-in's included (a write can still be
        /// refused — by its state or by the disk).
        writable: bool,
        /// `ok` | `missing` (not there or not a folder — its items read as absent) | `unreadable` (there but cannot be
        /// read, did not answer, or overlaps an earlier mount — a launch reaching it is refused), checked now.
        state: String,
        /// Why `state` is not `ok`.
        state_why: Option<String>,
        /// The built-in only, when it reads `ok`: how many files Engram ships have nothing at their path in its copy on
        /// disk (deleted, moved away or never copied — a folder above the path missing counts too) — exactly the files
        /// `library.restoreDeletedDefaults` copies back; a path held by something else (a folder, or a file that is no
        /// library item) or behind a link is not counted. `null` = a user mount, a built-in that cannot be read, or the
        /// shipped files are not known (the daemon could not read them at start).
        deleted_defaults: Option<u32>,
    }

    /// What points at a mount's name from outside it: references in the preset files of the other mounts (each listed
    /// entry counts) and agents with an attachment in it.
    struct PointingRow {
        presets: u32,
        agents: u32,
    }

    /// What a harness loads a folder file as — `SkillRoot` = a folder it walks for skills by itself.
    enum FolderLoadKindWord {
        Instructions,
        Rule,
        Skill,
        Agent,
        Command,
        SkillRoot,
    }

    /// One file (or skill root) of a folder preview.
    struct PreviewItemRow {
        /// Relative to the folder, `/`-separated.
        path: String,
        kind: FolderLoadKindWord,
    }

    /// An entry the harness may load whose answer could not be predicted.
    struct PreviewUnsureRow {
        /// Relative to the folder, `/`-separated.
        path: String,
        /// `null` = the entry could hold items of several kinds.
        kind: Option<FolderLoadKindWord>,
        /// `unreadable` | `front_matter` | `link` | `dashes_in_front_matter` | `unclear_paths` | `empty_body` |
        /// `hook_keys` | `skill_file_in_command_folder`.
        why: String,
        /// The read error (`unreadable`) or the parser's message (`front_matter`); else `null`.
        message: Option<String>,
        /// The front matter's line in the file (`front_matter`); else `null`.
        line: Option<u32>,
    }

    /// The name a harness gives a loaded skill.
    struct PreviewSkillNameRow {
        /// The skill's `SKILL.md`, relative to the folder.
        path: String,
        name: String,
    }

    /// What one harness in one mode loads from a folder.
    struct PreviewSetRow {
        loads: Vec<PreviewItemRow>,
        /// What another mode of the same harness loads and this one does not.
        omitted: Vec<PreviewItemRow>,
        /// The rows of `loads` the launch carries itself (the rest the harness reads from the folder).
        carried: Vec<PreviewItemRow>,
        unsure: Vec<PreviewUnsureRow>,
        /// Skills that fail the harness's format check — the harness skips them.
        malformed: Vec<PathReasonRow>,
        skill_names: Vec<PreviewSkillNameRow>,
    }

    /// One harness and mode of a folder preview.
    struct PreviewLoadRow {
        harness: String,
        mode: AgentOutputFormat,
        /// The harness reads the folder itself at launch, so the set is a prediction.
        predicted: bool,
        set: PreviewSetRow,
        /// Why a file read got no answer (e.g. `timeout`, budget spent) — the reason only, not the file; the set may
        /// lack what that file decides.
        unread: Option<String>,
    }

    /// Why `preset.add` would refuse the folder.
    struct PreviewRefusalRow {
        /// As given.
        path: String,
        /// `folder-path-relative` | `folder-path-cli-unsafe` | `folder-not-found` | `folder-unreadable`.
        code: String,
        /// For `folder-not-found`: missing or not a folder. For `folder-unreadable`: the OS error, a timeout or a share
        /// not reachable.
        why: Option<String>,
    }

    // ── Agent presets (`agent.presets` · `attachPreset` · `detachPreset` · `reorderPresets` — ADR-0386) ─────────────

    // ADR-0341
    /// A folder entry an agent's presets reach, and the presets it came through.
    struct AgentFolderRow {
        /// The normalized absolute path.
        path: String,
        /// The presets it came through, outermost first.
        via: Vec<String>,
        /// Its line in the last preset of `via`.
        line: u32,
        /// `ok` | `missing` | `not_a_directory` | `unreadable`; `null` = not checked.
        status: Option<String>,
        /// Why it is `unreadable` (the OS error, a timeout or a share not reachable); else `null`.
        status_why: Option<String>,
    }

    /// An agent's presets as `agent.presets` shows them — every agent-preset edit answers it after the change.
    struct AgentPresetsView {
        agent_id: String,
        name: String,
        /// The Default slot (`built-in/presets/default.yaml`) is on.
        default_preset: bool,
        /// The attached library presets as the agent stores them, in attach order.
        presets: Vec<String>,
        cwd: String,
        /// Why the working folder cannot be changed now — `running` | `preparing` | `conversed`; `null` = it can.
        workspace_lock: Option<String>,
        harness: String,
        mode: AgentOutputFormat,
        /// The attachments' edition — pass it as `base_rev` to `agent.reorderPresets`.
        base_rev: String,
        /// `false` = its harness takes no preset (no settings check): the rows below stay empty and a launch ignores
        /// the presets.
        takes_presets: bool,
        /// The folder entries its presets reach, in expansion order.
        folders: Vec<AgentFolderRow>,
        conflicts: Vec<ProblemRow>,
        /// Every other problem, inner presets' included. A launch leaves out the `missing` rows (and the
        /// `library_unavailable` row of a library mount that is not registered or not there) and refuses on the others.
        problems: Vec<ProblemRow>,
        /// What a launch would leave out on purpose. What it leaves out because it was not found is in `problems`.
        notices: Vec<LaunchNoticeRow>,
    }

    /// "Preset attached to new agents" as `agent.newAgentPreset` answers it — `preset` = the preset new agents get
    /// (`null` = nothing), `set` = false while it is not set — never set, or reset to the default by a delete (then
    /// `built-in/presets/default.yaml`).
    struct NewAgentPresetRow {
        preset: Option<String>,
        set: bool,
    }

    /// One agent of `agent.rosterSummary`.
    struct RosterSummaryRow {
        agent_id: String,
        name: String,
        harness: String,
        mode: AgentOutputFormat,
        /// `false` = its harness takes no preset: `reasons`, `skipped` and `omissions` empty.
        takes_presets: bool,
        /// `blocked` (`reasons` or `last_refusal` not empty) | `warning` | `none`.
        severity: String,
        /// Why a launch would be refused now, as the launch refusal's rows.
        reasons: Vec<ProblemRow>,
        /// The rows a launch would skip (not found, or in a mount that is not registered or not there).
        skipped: Vec<ProblemRow>,
        /// What this agent's harness and mode leave out of its presets (a launch carries it as a notice).
        omissions: Vec<LaunchNoticeRow>,
        /// The rows only a launch finds — the working folder, the command line, a folder entry or library file it could
        /// not read, a harness that did not answer — its last launch was refused with, whoever asked for it, less those in
        /// `reasons`. A launch refused for a mount that cannot be read does not check most of these, so the rows of the one before
        /// it stay. Empty = its last launch started a process or failed for another reason, its working folder was
        /// changed since (the working-folder rows), or no launch was refused since the daemon started.
        last_refusal: Vec<ProblemRow>,
    }

    // errors lists only codes **specific to this command** — argument rejection (INVALID_ARGUMENT) and internal failure (INTERNAL)
    //   are emitted by the table, so `CommandSpec::advertised_errors` adds them automatically.

    /// The whole roster — name · liveness · working folder · parent — and the state of the roster store (`store`).
    #[effect(Read)]
    #[since(1)]
    "agent.list" => args AgentListArgs {}
                 -> ok   AgentListOk { agents: Vec<AgentRow>, store: RosterStoreRow }
                 errors [];

    // ADR-0307
    // ★The head `targets[i]: ` of the failure text is a contract★ — the shell (TRD S28 §5-1) traces a failure back to its own argument
    //   name by this head.
    //   The shell does not depend on this crate, so compilation does not stop if it changes. The place building the head =
    //   `target_failure` · the pinning test =
    //   `tests::the_resolve_failure_prefix_is_a_stable_contract`.
    /// Resolves 1–8 words pointing at agents (name or id) at once — `agents` is in the same order as the request. The resolving rules are the same as other verbs
    /// taking `target` (exact id match first · then exact name match — case-sensitive · asleep agents included).
    /// `live` = `state` of `agent.list` is `live`. If even one cannot be resolved, it returns no line and fails. The text of a failure caused by one word
    /// always starts with `targets[i]: ` (i = that word's position counting from 0) — INVALID_ARGUMENT = an empty word (only whitespace) ·
    /// NOT_FOUND = no such agent (the trailing `candidates` of the text = names worth choosing, in name order · `none` if the roster is empty) ·
    /// CONFLICT = that name exists two or more times (the trailing `candidates` of the text = those ids — call again by id). If the count is outside 1–8,
    /// it is INVALID_ARGUMENT without that head.
    #[effect(Read)]
    #[since(8)]
    "agent.resolve" => args AgentResolveArgs {
        targets: Vec<String>,
    } -> ok AgentResolveOk {
        agents: Vec<ResolvedAgentRow>,
    } errors [NOT_FOUND, CONFLICT];

    /// Starts an agent: wakes an existing one (`target`) or creates one in `cwd` and starts it.
    /// A preset item that is not found, or the items of a library mount that is not registered or not there, do not
    /// block: they are left out and named in `notices` (one notice per mount, with `mount`). A blocked launch starts
    /// nothing and is `CONFLICT` with `args.reasons`, one row per reason by `kind`: `broken` {kind, item, via, code,
    /// args, line?} (a folder entry that cannot be read included; a working folder that is not there is the item
    /// `working-folder:<path>`, code `working-folder-not-found`, args {cwd, why: `missing` | `not a folder`} — restore
    /// it, or change it with `agent.setWorkspace` while the agent has never conversed) · `conflict` {kind, items: [{item, via}], code, args,
    /// line?} · `library_unavailable` {kind, code, args: {mount, message}, line?} (a library mount that exists but
    /// cannot be read). Fix the listed items, then start again.
    /// With `cwd`, a launch blocked before the agent is added answers `CONFLICT` with `args.reasons` and creates
    /// nothing; a start failure after the add is `INTERNAL` with `args.agent_id` (plus `args.reasons` when blocked) —
    /// start that agent by target, do not create another. A new agent gets "Preset attached to new agents"
    /// (`agent.newAgentPreset`) unless `presets` is given — but no Default slot while the default preset
    /// (`built-in/presets/default.yaml`) is missing.
    // ADR-0369
    // ADR-0387
    // ADR-0490
    // ADR-0520 decision 6
    // ADR-0583
    #[effect(Write)]
    #[since(1)]
    #[deadline(Launch)]
    "agent.spawn" => args AgentSpawnArgs {
        /// The target to wake (name or id). Mutually exclusive with cwd.
        target: Option<String>,
        /// The working folder to create and launch anew. Mutually exclusive with target.
        cwd: Option<String>,
        /// Used only when creating anew — does not apply to waking.
        name: Option<String>,
        /// With `cwd`: the harness id to create (as `agent.new`'s `harness`). ★Required with `cwd`★ — there is no default.
        harness: Option<String>,
        /// With `cwd`: `Terminal` | `StreamJson` (`Chat` = the same). Unspecified = the harness's default (built-ins: `StreamJson`).
        mode: Option<AgentModeWord>,
        /// With `cwd` only (INVALID_ARGUMENT with `target`): exactly the presets to attach, judged as
        /// `agent.attachPreset` judges them — `built-in/presets/default.yaml` turns the Default slot on; `[]` = nothing.
        /// Unspecified = "Preset attached to new agents".
        presets: Option<Vec<String>>,
    } -> ok AgentSpawnOk {
        agent_id: String,
        name: String,
        state: String,
        created: bool,
        /// Launch notices, each set shown once per agent — empty when nothing was launched or this agent was
        /// already shown the same set.
        notices: Vec<LaunchNoticeRow>,
        /// With `state` `preparing`: the adapter it waits for — it starts once that is installed (`runtime.status`
        /// shows the progress); `null` otherwise.
        runtime: Option<SpawnRuntimeRow>,
        /// With `presets`: what was attached, in order (`built-in/presets/default.yaml` first when the Default slot is on);
        /// else `null`.
        attached: Option<Vec<String>>,
        /// The `presets` not attached, and why; empty without `presets`.
        skipped: Vec<SkippedRow>,
    } errors [NOT_FOUND, CONFLICT];

    /// Registers a new agent in the roster (does not launch it — it stays asleep). `presets` are judged as
    /// `agent.attachPreset` judges them: the agent is created with what can be attached, each one left out is in
    /// `skipped` with why. CONFLICT `library-unavailable` (a library preset named while the library cannot be read —
    /// with `mount` when that preset's mount cannot be read) or `root-generation-stale` creates nothing. Without
    /// `presets` it gets "Preset attached to new agents" (`agent.newAgentPreset`). While the default preset
    /// (`built-in/presets/default.yaml`) is missing, a new agent gets no Default slot — named in `presets`, it is skipped
    /// `not-found`.
    // ADR-0386
    // ADR-0520 decision 6
    #[effect(Write)]
    #[since(1)]
    "agent.new" => args AgentNewArgs {
        cwd: String,
        name: Option<String>,
        /// `Terminal` | `StreamJson` (`Chat` = the same). Unspecified = the harness's default (built-ins: StreamJson).
        mode: Option<AgentModeWord>,
        /// Which agent harness to run — its id (`harness.list`; any case). ★**Required. Unspecified is rejected**★ (2026-09-08).
        ///
        /// Unspecified used to mean `Claude`. Since there came to be two harnesses, that silent default folds **not choosing**
        /// and **choosing claude** into the same value — it is the shape already removed from the spawn packet for the same reason
        /// (`MISSING_HARNESS`), and leaving only this door would split that decision per entry.
        harness: String,
        /// Exactly the presets to attach — `built-in/presets/default.yaml` turns the Default slot on; `[]` = nothing. Unspecified =
        /// "Preset attached to new agents" (`agent.newAgentPreset`).
        // ADR-0490 decision 5
        presets: Option<Vec<String>>,
        /// With `presets` only — the value `library.status` answered; refuses if a mount changed since (checked when
        /// the presets are judged, just before the create). Unspecified = the current mounts.
        root_generation: Option<u64>,
    } -> ok AgentNewOk {
        agent_id: String,
        name: String,
        state: String,
        /// The `presets` not attached, and why; empty without `presets`.
        skipped: Vec<SkippedRow>,
    } errors [CONFLICT];

    /// "Preset attached to new agents" — what every new agent gets unless its creation names `presets` (`agent.new`,
    /// `agent.spawn --cwd`, `agent.spawnInto`, the screen's create menus). `preset` = the preset path
    /// (`built-in/presets/default.yaml` = the Default slot), `null` = nothing; `set` = false while it is not set — never set, or reset
    /// to the default by a delete (then `built-in/presets/default.yaml`). While the default preset is missing, a new agent
    /// gets no Default slot; the setting itself is kept and applies again once the file is back.
    // ADR-0490
    // ADR-0520 decision 6
    #[effect(Read)]
    #[since(10)]
    "agent.newAgentPreset" => args AgentNewAgentPresetArgs {}
        -> ok AgentNewAgentPresetOk {
            preset: Option<String>,
            set: bool,
        } errors [];

    /// Sets "Preset attached to new agents". `preset` = `built-in/presets/default.yaml` (the Default slot — accepted
    /// while its file is missing too: new agents get it once the file is back) or a library preset, judged as
    /// `agent.attachPreset` judges it — one it would skip refuses (NOT_FOUND `not-found` · INVALID_ARGUMENT
    /// `wrong-kind` · `item-path-invalid`); `null` = new agents get nothing. Existing agents do not change. Answers the
    /// setting as stored. CONFLICT `library-unavailable` (a library preset named while its mount cannot be read) or the
    /// agents store not accepting the change.
    // ADR-0490
    #[effect(Write)]
    #[since(10)]
    "agent.setNewAgentPreset" => args AgentSetNewAgentPresetArgs {
        /// ★`null` = none · **an absent field is rejected**★ — the outer Option = whether it was carried.
        preset: Option<Option<String>>,
    } -> ok AgentSetNewAgentPresetOk {
        preset: Option<String>,
        set: bool,
    } errors [NOT_FOUND, CONFLICT];

    /// Changes the display name.
    #[effect(Write)]
    #[since(1)]
    "agent.rename" => args AgentRenameArgs {
        target: String,
        name: String,
    } -> ok AgentRenameOk {
        agent_id: String,
        /// The settled name — may differ from the requested name (roster uniqueness suffix).
        name: String,
        outcome: String,
    } errors [NOT_FOUND, CONFLICT];

    /// Changes the parent in the tree.
    #[effect(Write)]
    #[since(1)]
    "agent.move" => args AgentMoveArgs {
        target: String,
        /// The new parent (name or id). ★`null` = detach to top level · **an absent field is rejected**★ — so that a single typo field
        /// does not silently run as a hierarchy release, absence and `null` are told apart (the outer Option = whether it was carried).
        parent: Option<Option<String>>,
    } -> ok AgentMoveOk {
        agent_id: String,
        name: String,
        parent: Option<String>,
    } errors [NOT_FOUND, CONFLICT];

    /// Changes an agent's working folder. `cwd` must be an existing absolute folder, else INVALID_ARGUMENT
    /// `workspace-not-found` {cwd, why} — `why` also says `not absolute`, or that the folder did not answer in time
    /// (`timeout`), could not be read, or is on a network share that is not reachable (`share not reachable`). Only an
    /// asleep agent that has never conversed can change it: CONFLICT `workspace-locked` {reason: `running` |
    /// `preparing` | `conversed` | `changing`}. The agent keeps its name.
    // ADR-0386
    #[effect(Write)]
    #[since(9)]
    "agent.setWorkspace" => args AgentSetWorkspaceArgs {
        target: String,
        cwd: String,
    } -> ok AgentSetWorkspaceOk {
        agent_id: String,
        name: String,
        /// The folder as stored.
        cwd: String,
    } errors [NOT_FOUND, CONFLICT];

    /// Registers a copy of an agent beside it (the same parent), asleep, named after it with the next number
    /// (`bob` → `bob(1)`): the same harness, mode, folder, env and presets, with no conversation or history.
    /// INVALID_ARGUMENT when the original's harness is not one a create may pick now, or the original runs a plain
    /// program; CONFLICT at the roster ceiling.
    /// After a timeout or an unknown outcome, check `agent.list` before calling again.
    // ADR-0386
    #[effect(Write)]
    #[since(9)]
    "agent.duplicate" => args AgentDuplicateArgs {
        target: String,
    } -> ok AgentDuplicateOk {
        agent_id: String,
        name: String,
        state: String,
    } errors [NOT_FOUND, CONFLICT];

    /// The screen's acknowledgement that a person was shown a launch's notices: `token` = the `notice_token` of that
    /// launch's reply. The set is then recorded as shown for the agent, so the same set does not show again. Idempotent:
    /// a repeat, a token a later launch replaced, or one from before a daemon restart records nothing (`recorded`
    /// false). Screen use — `agent.spawn` records its notices with its own reply.
    // ADR-0491
    #[effect(Write)]
    #[since(10)]
    "agent.noticesShown" => args AgentNoticesShownArgs {
        target: String,
        token: String,
    } -> ok AgentNoticesShownOk {
        /// The record changed.
        recorded: bool,
    } errors [NOT_FOUND, CONFLICT];

    /// The list of inputs a live agent received mid-turn without confirmation yet that they were accepted (non-terminal only). `state` = `queued` (before confirmation —
    /// we hold it or handed it to the agent and wait for the outcome. codex hands it over by steer when the running turn's tool ends, or to the next turn if the turn
    /// ends without a tool · claude hands it to the CLI queue right away) | `sent` (codex handed it to the agent and waits for the echo saying it was received
    /// — cancelling does not remove it) | `unconfirmed` (handed over but unknown whether it was accepted —
    /// it stays on the list and mail waits for that outcome, and cancelling removes it right away · ★no harness emits it today★ — that stage of codex
    /// was removed, ADR-0235) | `cancelling` (a cancel was requested — stays until the agent produces an outcome).
    /// `cancel.answer` = `none` (no answer yet) | `not_removed` (the agent answered it could not remove it, or the request failed) ·
    /// `cancel.vendor_closed` = the agent already closed that entry.
    /// `stopped_after_error` = the previous turn ended with a real error and no turn has ended successfully since — meanwhile mail
    /// does not go in automatically (kernel `last_end_failed`). User text codex holds may go out again the moment new user text comes in
    /// (ADR-0235 decision 4). An asleep agent holds no list (NOT_FOUND).
    #[effect(Read)]
    #[since(5)]
    "agent.listQueuedInputs" => args AgentListQueuedInputsArgs {
        target: String,
    } -> ok AgentListQueuedInputsOk {
        inputs: Vec<QueuedInputRow>,
        /// The seq of the last list event the rows reduced (`null` = none yet). Compared only within `epoch` — for reattach comparison.
        as_of_seq: Option<u64>,
        /// Incarnation marker — compared only for match/mismatch.
        epoch: u32,
        stopped_after_error: bool,
    } errors [NOT_FOUND, CONFLICT];

    /// Cancels one entry of the waiting list (the same command as the ✕ on screen) — `outcome` = `cancelled` (withdrawn right away) |
    /// `requested` (a cancel was requested — the list shows the outcome). An id not on the list is NOT_FOUND. CONFLICT = the name is
    /// ambiguous (two or more with the same name — point at it by id) or a connected viewer holds this agent's input (try again after it lets go).
    #[effect(Write)]
    #[since(5)]
    "agent.cancelQueuedInput" => args AgentCancelQueuedInputArgs {
        target: String,
        /// ★Required★ — no default like 「the most recent if absent」 (TRD §5-6).
        input_id: String,
    } -> ok AgentCancelQueuedInputOk {
        outcome: String,
    } errors [NOT_FOUND, CONFLICT];

    /// Interrupts the running turn (≠ kill — the process lives). `outcome` = `requested` (the interrupt was sent — whether the turn actually stopped is announced by the turn-end event).
    /// NOT_FOUND = no such agent or it is asleep. CONFLICT = the name is ambiguous · there is no turn to interrupt · this agent
    /// does not support interrupt · a connected viewer holds this agent's input.
    #[effect(Write)]
    #[since(6)]
    "agent.interrupt" => args AgentInterruptArgs {
        target: String,
    } -> ok AgentInterruptOk {
        outcome: String,
    } errors [NOT_FOUND, CONFLICT];

    /// The usage limits of one harness (5-hour · weekly · per-model weekly) — the values the daemon holds. If the next automatic query time has passed,
    /// it launches a query here (or attaches to one in progress) and waits up to 5 seconds for it to end — past that it answers with the held value with
    /// `in_flight` = true and the query continues. `served` = `Fresh` (a value fetched by the query this request waited for) |
    /// `Cached`. `state` = `Ready` | `NotInstalled` | `NeedsLogin` | `Unavailable` (this account has no limit info — no windows
    /// are carried) | `Failed` (`next_attempt_in_secs` = until the next automatic query) | `Rejected` (upstream refused —
    /// until `retry_in_secs` passes, even `usage.refresh` does not query). Even on failure, the windows are the last known values.
    /// The cause of an abnormal state = `detail_kind` (category word) · `detail_code` (the number upstream gave) · `upstream` (upstream
    /// original text — secrets masked · 200 chars). A window's `left_pct` = the amount left (`used_pct` is the amount used), and `null` means unknown (not
    /// 0). Time fields are relative seconds as of the moment of answering, and only `resets_at` is epoch seconds. A harness whose field this daemon does not hold is
    /// NOT_FOUND.
    #[effect(Read)]
    #[since(6)]
    "usage.get" => args UsageGetArgs {
        /// Whose limits — a harness id, the same word as `agent.new`.
        harness: String,
    } -> ok UsageVendorRow {
        /// The harness id, as `harness.list` writes it.
        harness: String,
        /// The account within the same harness — always `"default"` for now (the daemon's default login).
        account_key: String,
        plan: Option<String>,
        /// Only the windows the vendor gave — in the order 5-hour · weekly · per-model weekly. Windows with unknown utilization (`used_pct: null`) are carried too.
        windows: Vec<UsageWindowRow>,
        /// The query is still in progress — the values of this row are from before that query.
        in_flight: bool,
        served: UsageServedWord,
        state: UsageStateWord,
        /// Carried only for `Failed` — seconds left until the next automatic query (0 if already passed).
        next_attempt_in_secs: Option<u64>,
        /// Carried only for `Rejected` — until these seconds pass, even a forced refresh sends no query.
        retry_in_secs: Option<u64>,
        /// The category word of an abnormal state (e.g. `timeout`·`rpc_error`) — an untranslated string. `null` = the cause is unknown.
        detail_kind: Option<String>,
        /// The number upstream gave (Codex JSON-RPC `error.code`).
        detail_code: Option<i64>,
        /// The upstream original text (secrets masked · whitespace-class controls become spaces · 200 chars) — it goes only to the UI and this row, not to logs.
        ///
        /// ★The `Debug` of this type prints the original as is — do not put it into logs with `{:?}` or a tracing `?` field, whether the whole row or this
        ///   field★. The declaration macro always derives `Debug` and there is no door to turn it off per type, so it cannot be hand-written like the masked `Debug` (agent
        ///   `usage::UpstreamText` · protocol `UsageStateDetail`). The result log after the deadline carries no answer (daemon
        ///   `command_delivery::log_late_local`).
        upstream: Option<String>,
    } errors [NOT_FOUND];

    /// Forces a new query of the usage limits (the same command as ⟳ on screen) — launches a query (or attaches to one in progress) and waits up to 5 seconds for
    /// it to end, answering with the same row as `usage.get`. There is no call interval limit — it queries again even if the previous query just ended,
    /// and if frequent, upstream may refuse (that refusal may show only as `Failed`, not `Rejected`). Answering with the held value (`Cached`)
    /// without querying = the upstream refusal period remains (even if a value came in during the refusal and `state` is
    /// `Ready`, the period remains — `retry_in_secs` is not carried then). Even if the query fails or does not end within 5 seconds, it is
    /// `Cached` (the query did go out then). The meaning of the fields is the same as `usage.get`. A harness whose field this daemon does not hold is NOT_FOUND.
    #[effect(Write)]
    #[since(6)]
    "usage.refresh" => args UsageRefreshArgs {
        /// Whose limits — a harness id, the same word as `agent.new`.
        harness: String,
    } -> ok UsageRefreshOk {
        // ★The fields must not differ by a character from `UsageVendorRow`★ — the macro builds a new return struct per command, so two
        //   commands cannot share a type. The pairing is `From<UsageVendorRow>` (destructuring — compilation stops on
        //   divergence) and the test comparing the two return schemas' bytes. Field meanings: the `UsageVendorRow` doc.
        /// The harness id, as `harness.list` writes it.
        harness: String,
        account_key: String,
        plan: Option<String>,
        windows: Vec<UsageWindowRow>,
        in_flight: bool,
        served: UsageServedWord,
        state: UsageStateWord,
        next_attempt_in_secs: Option<u64>,
        retry_in_secs: Option<u64>,
        detail_kind: Option<String>,
        detail_code: Option<i64>,
        /// Upstream original text — ★`Debug` prints the original; do not put it into logs with `{:?}`★ (the doc of `UsageVendorRow.upstream`).
        upstream: Option<String>,
    } errors [NOT_FOUND];

    // ADR-0439 · ADR-0441: the harness registry read through [`HarnessLookup`] — the daemon adapts its registry.
    /// The agent harnesses (agent program kinds such as Claude Code or Codex): the built-in ones first, then those the
    /// daemon found in its plugin folders in scan order, one row each: `id` (the word other commands take), `name`,
    /// `source` (`Builtin` | `Plugin`), `selectable` (whether a create may pick it now — `selectable_why` says why not),
    /// `modes` (`terminal` · `chat` — the ones it launches in now), `plugin` (the plugin module that carries it — `null`
    /// for a built-in), `folder` (the plugin folder — `null` for a built-in), `state` = `Loading` (its module is still
    /// compiling) | `Ready` | `Error` (the plugin did not load — `error` says why) | `Disabled` (it trapped too often and
    /// stays off until the daemon restarts — `error` says why). A plugin that admitted no harness — its manifest cannot be
    /// read, or it was refused (an id already taken, an unsupported api) — is one `Error` row under its folder name, never
    /// a second row of an id another harness holds. `icons` = true adds each harness's icon as a `data:` URI in `icon` —
    /// for the screen; leave it off, an icon is not text.
    #[effect(Read)]
    #[since(9)]
    "harness.list" => args HarnessListArgs {
        icons: Option<bool>,
    } -> ok HarnessListOk {
        harnesses: Vec<HarnessRow>,
    } errors [];

    /// The plugin runtime the daemon installs in the background — the pinned Node.js (`node`) and each adapter a plugin
    /// demands (`adapters`) — each with its `state`: `Ready` | `Override` (installed — `path`) | `Failed` (`reason`, and
    /// `url` = the origin of a failed download) | `Unavailable` (`reason`: no lock in this build, no Node build for this
    /// host, prefetch off) | `Queued` · `Downloading` (`bytes` of `total`) · `Verifying` · `Unpacking` · `Installing`
    /// (in progress — ask again in a few seconds). Nothing starts an install; the daemon does it on its own. `revision`
    /// grows with every change and starts again at 0 when the daemon restarts.
    // ADR-0469
    #[effect(Read)]
    #[since(10)]
    "runtime.status" => args RuntimeStatusArgs {} -> ok RuntimeStatusOk {
        revision: u64,
        node: RuntimeEntryRow,
        adapters: Vec<RuntimeAdapterRow>,
    } errors [];

    /// The open terminals (PowerShell, Command Prompt) in the order they were opened — they are no agents and stand in no `agent.list`. One
    /// that ended with exit code 0 or was closed is not listed. `store` = the file they come back from after a daemon restart, as the
    /// `store` of `agent.list`. No command reads a terminal's screen or types into it.
    // ADR-0603
    #[effect(Read)]
    #[since(13)]
    "terminal.list" => args TerminalListArgs {} -> ok TerminalListOk {
        terminals: Vec<TerminalListRow>,
        store: StoreStatusRow,
    } errors [];

    /// Closes a terminal for everybody who shows it, unasked: its shell and the programs started from it end — window programs (such as
    /// Notepad) stay open — and every slot that shows it becomes empty. `terminal` = the `id` of `terminal.list`. Answers after the end.
    /// After a timeout look at `terminal.list`: a terminal that is gone is `NOT_FOUND`.
    // ADR-0603
    #[effect(Write)]
    #[since(13)]
    #[deadline(Launch)]
    "terminal.close" => args TerminalCloseArgs {
        terminal: String,
    } -> ok TerminalCloseOk {
        terminal: String,
    } errors [NOT_FOUND, CONFLICT];

    // ADR-0386
    // A library refusal carries `args` = {code, args, line?}: `code` is the fixed reason, `args` its arguments. Every
    //   refusal applied nothing (`library-config-write-failed` aside: the mount change is live but not saved, and
    //   repeating the same call saves again — ADR-0381 · ADR-0400 decision 14).

    /// The library's mounts now, in order — each with its `name`, its folder `path`, `default` (at the default place),
    /// `builtin` (the built-in mount `built-in`, always last) and `state` (+ `state_why`; checked now); `config`
    /// (library.json) = `ok` | `read_only` | `corrupt` | `unsaved` (+ `config_why`; `unsaved` = a mount change is live
    /// but not saved), `suggested_new` = the default place. `root_generation` = pass it to an edit, which then refuses
    /// if a mount changed since (CONFLICT `root-generation-stale`). CONFLICT `library-unavailable` only from a daemon
    /// that runs no library.
    #[effect(Read)]
    #[since(9)]
    "library.status" => args LibraryStatusArgs {} -> ok LibraryStatusOk {
        daemon_id: String,
        mounts: Vec<MountStatusRow>,
        config: String,
        config_why: Option<String>,
        suggested_new: String,
        root_generation: u64,
    } errors [CONFLICT];

    // ADR-0400
    // The mount commands answer the status after the change. A failed save (CONFLICT `library-config-write-failed`)
    //   leaves the change live: repeat the same call to save it — a repeat whose change is already live answers
    //   success. After a timeout, read `library.status` before repeating.

    /// Registers the absolute folder `path` as the mount `name` (`create` makes the folder once the overlap check passed — a
    /// refused check creates nothing; no file is copied or moved) and saves it in library.json; answers the status and `already_pointing` — references that already named
    /// `name` and now resolve into the folder. The same name already at the same folder only saves again.
    /// INVALID_ARGUMENT `mount-name-invalid` (one name: no `/ \ :`, no leading `.`, at most 64 characters, not
    /// `built-in`) · `item-path-invalid` (a relative path); CONFLICT `mount-name-taken` · `mount-overlaps` (`with` =
    /// `mount` + `mount` — another mount's folder, the built-in's included, inside or holding it; the shipped originals
    /// the built-in is copied from count as the built-in's) ·
    /// `library-config-read-only` (nothing done) · `library-root-unusable` (the folder cannot be used, or whether it
    /// overlaps could not be told — nothing published) · `library-unavailable` (the run's first overlap check of the
    /// saved mounts has not finished — nothing done; repeat the call) · `library-config-write-failed`.
    #[effect(Write)]
    #[since(9)]
    "library.addMount" => args LibraryAddMountArgs {
        name: String,
        path: String,
        /// Create the folder first. Unspecified = false.
        create: Option<bool>,
    } -> ok LibraryAddMountOk {
        // ★The status fields must not differ by a character from `LibraryStatusOk`★ — the pairing destructures it
        //   (`library_commands/answers.rs`); field meanings: `library.status`.
        daemon_id: String,
        mounts: Vec<MountStatusRow>,
        config: String,
        config_why: Option<String>,
        suggested_new: String,
        root_generation: u64,
        already_pointing: PointingRow,
    } errors [CONFLICT];

    /// Unregisters the mount `mount` — no file is touched, ever; adding it back restores every reference. Answers the
    /// status, `now_absent` — references that name it and now read as absent (a launch skips them with one notice) —
    /// and `outcome` = `removed`, or `saved_only` when the mount was already gone because an earlier removal's save
    /// failed (only library.json was written). NOT_FOUND `mount-not-found`; CONFLICT `mount-reserved` (`built-in`) ·
    /// `library-config-read-only` · `library-unavailable` (as `library.addMount`) · `library-config-write-failed`;
    /// INVALID_ARGUMENT `mount-name-invalid`.
    #[effect(Write)]
    #[since(9)]
    "library.removeMount" => args LibraryRemoveMountArgs {
        mount: String,
    } -> ok LibraryRemoveMountOk {
        // ★The status fields must not differ by a character from `LibraryStatusOk`★ — the pairing destructures it
        //   (`library_commands/answers.rs`); field meanings: `library.status`.
        daemon_id: String,
        mounts: Vec<MountStatusRow>,
        config: String,
        config_why: Option<String>,
        suggested_new: String,
        root_generation: u64,
        now_absent: PointingRow,
        outcome: String,
    } errors [NOT_FOUND, CONFLICT];

    /// Points the mount `mount` at the absolute folder `path` under the same name (`create` makes it first; no file is
    /// copied or moved; references do not change) and saves it in library.json; answers the status. Pointing it at the
    /// folder it already has only saves again. Refusals as `library.addMount` except `mount-name-taken`, judged against
    /// every other mount, plus NOT_FOUND `mount-not-found` and CONFLICT `mount-reserved` (`built-in`).
    #[effect(Write)]
    #[since(9)]
    "library.relocateMount" => args LibraryRelocateMountArgs {
        mount: String,
        path: String,
        /// Create the folder first. Unspecified = false.
        create: Option<bool>,
    } -> ok LibraryRelocateMountOk {
        // ★The status fields must not differ by a character from `LibraryStatusOk`★ — the pairing destructures it
        //   (`library_commands/answers.rs`); field meanings: `library.status`.
        daemon_id: String,
        mounts: Vec<MountStatusRow>,
        config: String,
        config_why: Option<String>,
        suggested_new: String,
        root_generation: u64,
    } errors [NOT_FOUND, CONFLICT];

    /// Renames the mount `mount` to `to` and re-points every reference to `mount/…` (in the preset files of every
    /// mount that can be read, then in agents) at `to/…`; a case-only rename is allowed; saves library.json. When
    /// files would be rewritten, or references would stay as they are because their mount cannot be read, the first
    /// call applies nothing and answers CONFLICT `mount-rename-unconfirmed` with `plan` (`files` per mount with `git`
    /// — the mount is in a git working tree —, `unread` mounts with `paths` — their files that refer to `mount/…` and
    /// stay as they are; null: never walked, what in it refers is unknown —, `agents`, `whole_files` — rewritten
    /// whole, comments and quoting not kept —,
    /// `already_pointing`), `root_generation` and `plan_digest` (over the files in `plan` and its never-walked mounts); repeat with `yes` and that
    /// `root_generation` and `plan_digest` — both required whenever the plan needs confirmation: files to rewrite or
    /// references left unread (either missing: the same refusal; stale: `root-generation-stale` with a fresh `plan` and
    /// `plan_digest`). To have the unread files rewritten too, wait for their mount and call again
    /// instead of confirming. A confirmed call whose plan is no longer the one confirmed — a preset came to refer to
    /// `mount/…` or stopped, a mount came back or became unreadable — applies nothing and answers
    /// `mount-rename-unconfirmed` with the fresh `plan`; read it and confirm again. Answers the status, the pairs `fixed`, the files
    /// `written` and `skipped` with why, `stopped` when an IO failure or the agents' save stopped it part-way (the old
    /// name stays and the answer carries no `plan_digest` — call again: the repeat plans what is left, and a plan that
    /// needs confirmation is answered as above to confirm with its own tokens, while the tokens confirmed before the stop
    /// answer `mount-rename-unconfirmed` or `root-generation-stale` with that plan unless it is the confirmed one
    /// again — every written file came to refer to `mount/…` again), and `already_pointing` — references
    /// that already named `to` (0 for a case-only rename where names ignore case). A `skipped` row whose path is a mount
    /// name: that mount was never walked, so what in it refers to `mount/…` is unknown. `git` is null when it could not
    /// be told. NOT_FOUND `mount-not-found`; CONFLICT `mount-unusable` (`{mount, state, why}` — the
    /// mount cannot be read, so its own references could not be rewritten) · `mount-name-taken` · `mount-reserved`
    /// (`built-in`) · `library-config-read-only` · `library-unavailable` (as `library.addMount`; also when no first scan
    /// of the library could be applied, or a mount's folder — `mount` itself included — was lost during the rename:
    /// the old name stays, repeat after `library.status`) ·
    /// `library-config-write-failed`, or the agent store's refusal when it is read-only and agents would change;
    /// INVALID_ARGUMENT `mount-name-invalid`.
    #[effect(Write)]
    #[since(9)]
    "library.renameMount" => args LibraryRenameMountArgs {
        mount: String,
        to: String,
        /// Confirms the plan. Unspecified = false.
        yes: Option<bool>,
        /// The value the plan answered — required with `yes` whenever the plan needs confirmation (files to rewrite or
        /// references left unread).
        root_generation: Option<u64>,
        /// The `plan_digest` the plan answered — required with `yes` whenever the plan needs confirmation (files to
        /// rewrite or references left unread).
        plan_digest: Option<String>,
    } -> ok LibraryRenameMountOk {
        // ★The status fields must not differ by a character from `LibraryStatusOk`★ — the pairing destructures it
        //   (`library_commands/answers.rs`); field meanings: `library.status`.
        daemon_id: String,
        mounts: Vec<MountStatusRow>,
        config: String,
        config_why: Option<String>,
        suggested_new: String,
        root_generation: u64,
        fixed: Vec<RelinkPairRow>,
        written: Vec<String>,
        skipped: Vec<PathReasonRow>,
        stopped: Option<RelinkStopRow>,
        already_pointing: PointingRow,
        /// "Preset attached to new agents" as this call left it, when the same save changed it (re-pointed with the
        /// preset, or reset to the default by a detach); `null` = unchanged.
        new_agent_preset: Option<NewAgentPresetRow>,
    } errors [NOT_FOUND, CONFLICT];

    /// Every folder of the library, flat, by path; a skill folder is marked `skill`, a hook folder `hook`; each mount (a
    /// top folder) carries its `state`. The folders of a mount that cannot be read are left out and the mount is named in `unavailable`
    /// (the built-in mount `built-in` as any mount). CONFLICT `library-unavailable` when no scan of the library could be applied.
    #[effect(Read)]
    #[since(9)]
    "library.folders" => args LibraryFoldersArgs {} -> ok LibraryFoldersOk {
        folders: Vec<LibraryFolderRow>,
        unavailable: Vec<UnavailableMountRow>,
    } errors [CONFLICT];

    /// Re-reads `folder` (unspecified = the whole library) from disk and reports it: `changed` items, `problems` of the
    /// files re-read, `no_kind` (yaml files with no `kind` — not listed), `skipped_links` (links not entered) and
    /// `errors` (where reading failed — those items are kept as they were; a mount that could not be read, or one
    /// registered or moved during the scan and so not walked by it, is a row with its name as `path`; a row with no
    /// `path` = the folder asked for could not be read).
    /// Use it after changing
    /// library files outside Engram. It never refuses except for a `folder` that is
    /// not a library path (INVALID_ARGUMENT `item-path-invalid`).
    #[effect(Read)]
    #[since(9)]
    "library.refresh" => args LibraryRefreshArgs {
        folder: Option<String>,
    } -> ok LibraryRefreshOk {
        changed: u32,
        problems: Vec<PathReasonRow>,
        no_kind: Vec<String>,
        skipped_links: Vec<String>,
        errors: Vec<RefreshErrorRow>,
    } errors [];

    /// The items directly in `folder` (unspecified = the library's top, which holds only the mounts) and its plain
    /// subfolders. `query` searches name and
    /// description (case-insensitive) in every item below `folder` and answers matching rows only (no
    /// `folders`). `kinds` keeps only those kinds (unspecified or empty = all; a broken file counts as the kind it
    /// claims; a skill's `SKILL.md` matches only `SkillFile`, a hook's `hooks.json` only `HookFile`). A `folder` at or
    /// below a link answers one `path-through-link` row, which the filters do not apply to. Unspecified `folder` lists
    /// the mounts, each with
    /// its `state` — the built-in mount `built-in` among them; a `query` without `folder` searches the mounts
    /// that can be read and names the others in `unavailable`. CONFLICT `library-unavailable` (with `mount`) when
    /// `folder` is in a
    /// mount that cannot be read.
    #[effect(Read)]
    #[since(9)]
    "library.list" => args LibraryListArgs {
        folder: Option<String>,
        query: Option<String>,
        kinds: Option<Vec<LibraryKind>>,
    } -> ok LibraryListOk {
        folder: Option<String>,
        rows: Vec<ListRow>,
        folders: Vec<ListFolderRow>,
        unavailable: Vec<UnavailableMountRow>,
    } errors [CONFLICT];

    /// One item's detail: its row, its file on disk (`absolute`), the presets that list it (`presets_direct`) or reach
    /// it through nested presets (`presets_indirect`), the agents that attach it (`agents_direct` — a preset only) or a
    /// preset reaching it (`agents_indirect`), whether "Preset attached to new agents" names it (`new_agent_preset`),
    /// an instruction's `excerpt` and a settings file's field names (`settings_fields`); `row.references` counts the
    /// presets (`presets_direct` and `presets_indirect`), `agents_direct` and the setting — not `agents_indirect`. For the default preset (`built-in/presets/default.yaml`)
    /// `agents_direct` also holds the agents whose Default slot is on. With `text` it also reads the item's file — a skill or hook folder: its `SKILL.md` or `hooks.json` —
    /// and answers its `text` and `open`. NOT_FOUND `not-found` = no such item (a mount's name is not an item) or its
    /// file is gone; CONFLICT `library-unavailable` (with `mount` when the item's mount cannot be read), and with
    /// `text` `outside-mount` · `library-read-failed`; INVALID_ARGUMENT with `text`: `path-through-link` (a link
    /// below the mount folder) · `path-alias` (its names on disk are not the ones asked — a short name) · `wrong-kind`
    /// (the file became a folder or is no regular file).
    #[effect(Read)]
    #[since(9)]
    "library.read" => args LibraryReadArgs {
        path: String,
        /// Also read the item's file and answer `text` and `open`. Unspecified = false (references only).
        text: Option<bool>,
    } -> ok LibraryReadOk {
        row: ListRow,
        absolute: String,
        presets_direct: Vec<String>,
        presets_indirect: Vec<String>,
        agents_direct: Vec<AgentRefRow>,
        agents_indirect: Vec<AgentRefRow>,
        /// "Preset attached to new agents" (`agent.newAgentPreset`) names this preset — one of `row.references`.
        new_agent_preset: bool,
        excerpt: Option<String>,
        settings_fields: Vec<String>,
        /// With `text`: the file's text.
        text: Option<FileTextRow>,
        /// With `text`: where an OS open or reveal of the file may go; `null` also when a path of it is not valid
        /// Unicode.
        open: Option<OpenTargetRow>,
    } errors [NOT_FOUND, CONFLICT];

    /// Every file in the skill folder `folder`, a page at a time: `name`, `path`, `size` and `item` (a library
    /// item — `library.read` answers it). A page follows a depth-first walk, each folder's names in byte order; no other
    /// order is promised. `partial` = more remain — call again with the `cursor` answered — or a folder in it could not
    /// be listed (`unlisted` — also a folder holding more than 500 entries or lying more than 16 folders deep); a
    /// page may hold no rows while `partial`. Links, special files, dot names, temp names and names no library path
    /// can hold are not listed. NOT_FOUND `not-found`; INVALID_ARGUMENT `wrong-kind` (not a skill folder) ·
    /// `path-through-link` · `path-alias` · `cursor-invalid`; CONFLICT `outside-mount` · `library-unavailable` ·
    /// `library-read-failed`.
    #[effect(Read)]
    #[since(10)]
    "library.skillMembers" => args LibrarySkillMembersArgs {
        folder: String,
        /// The `cursor` the previous page answered. Unspecified = the first page.
        cursor: Option<String>,
    } -> ok LibrarySkillMembersOk {
        folder: String,
        rows: Vec<SkillMemberRow>,
        /// Where the next page starts; `null` = the walk ended.
        cursor: Option<String>,
        partial: bool,
        /// The folders below `folder` that could not be listed — what they hold is not in `rows`.
        unlisted: Vec<String>,
    } errors [NOT_FOUND, CONFLICT];

    /// One file of the skill folder `folder` by its `path` (as `library.skillMembers` answered it): its `text` and
    /// `open` as `library.read` with `text` answers them — a library item's `problem` too. INVALID_ARGUMENT
    /// `outside-skill-folder` (`path` is not below `folder`) · `item-path-invalid` · `wrong-kind` · `path-through-link`
    /// · `path-alias`; NOT_FOUND `not-found`; CONFLICT `outside-mount` · `library-unavailable` · `library-read-failed`.
    #[effect(Read)]
    #[since(10)]
    "library.skillMember" => args LibrarySkillMemberArgs {
        folder: String,
        path: String,
    } -> ok LibrarySkillMemberOk {
        path: String,
        text: FileTextRow,
        /// `null` when a path of it is not valid Unicode.
        open: Option<OpenTargetRow>,
    } errors [NOT_FOUND, CONFLICT];

    /// The reference graph from memory: agents → presets → nested presets → items, every library item a node (one no
    /// agent or preset refers to has no `used`), the broken references included. A field at its default (false,
    /// empty, null) is left out. An edge's `problem` is the launch check's code (`not-found` · `wrong-kind` ·
    /// `preset-cycle` …); a node's is its file's own error or its mount's state (`library-unavailable` — a reference
    /// into a mount that cannot be read is never judged `not-found`); `unavailable` names those mounts. A skill or a
    /// hook is one node at its folder. `target` (an agent) or `item` (a library path; a bare name only when one node
    /// has it) answers only the chain through that node — give one, not both — and `focus` names that node's id.
    /// NOT_FOUND = no such agent or item, or the agent is gone; CONFLICT = the agent name is taken twice, `item-ambiguous` (`candidates`), or
    /// `library-unavailable` when no scan of the library could be applied.
    #[effect(Read)]
    #[since(9)]
    "library.referenceGraph" => args LibraryReferenceGraphArgs {
        /// An agent (a name or an id) — the chain from it.
        target: Option<String>,
        /// A library path, or a bare file or folder name — the chain through it.
        item: Option<String>,
    } -> ok LibraryReferenceGraphOk {
        nodes: Vec<GraphNodeRow>,
        edges: Vec<GraphEdgeRow>,
        unavailable: Option<Vec<UnavailableMountRow>>,
        /// The id of the node `target` or `item` narrowed the graph to; absent for the whole graph.
        focus: Option<String>,
    } errors [NOT_FOUND, CONFLICT];

    /// Creates folder `name` in `parent` (unspecified: INVALID_ARGUMENT `virtual-root-read-only` — nothing is created
    /// at the library's top; a mount's name alone is a parent like any folder); answers its path. CONFLICT
    /// `name-exists` (nothing replaced) · `library-unavailable` (with `mount` when the parent's mount cannot be read — nothing is written into
    /// it) · `root-generation-stale` · `library-write-failed` (a retry after it may answer `name-exists` — the partial file
    /// or folder stays); NOT_FOUND `not-found` = the parent is missing.
    #[effect(Write)]
    #[since(9)]
    "library.newFolder" => args LibraryNewFolderArgs {
        parent: Option<String>,
        name: String,
        /// The value `library.status` answered — refuses if a mount changed since. Unspecified = the current mounts.
        root_generation: Option<u64>,
    } -> ok LibraryNewFolderOk {
        path: String,
    } errors [NOT_FOUND, CONFLICT];

    /// Creates file `name` of `kind` in `folder` (unspecified: refused as `library.newFolder`) from an empty template
    /// (`.md` or `.yaml` is added unless the name ends with it); answers its path. `Hook` = `hooks.json` holding
    /// `{"hooks": {}}`, which makes the folder a hook. Refusals as `library.newFolder`, plus INVALID_ARGUMENT
    /// `item-path-invalid` with `why` for a name ending in another kind's extension, and for a `Hook` whose `name` is not
    /// `hooks.json`, whose folder is a mount's top or whose folder holds a `SKILL.md`; CONFLICT `library-read-failed`
    /// when a `Hook`'s folder cannot be listed.
    #[effect(Write)]
    #[since(9)]
    "library.newFile" => args LibraryNewFileArgs {
        folder: Option<String>,
        name: String,
        kind: LibraryNewFileKind,
        /// The value `library.status` answered — refuses if a mount changed since. Unspecified = the current mounts.
        root_generation: Option<u64>,
    } -> ok LibraryNewFileOk {
        path: String,
    } errors [NOT_FOUND, CONFLICT];

    /// Re-points every reference to `from` (in preset files, then agents) at `to`; when `from` is missing it also
    /// re-points the other missing items of `from`'s folder whose names are in `to`'s folder (`more` of them). Answers
    /// the pairs `fixed`, the files `written`, the files `skipped` with why, and `stopped` when an IO failure stopped
    /// it after a write (run the same relink again once it is cleared). NOT_FOUND `not-found` = `to` is not in the
    /// library; INVALID_ARGUMENT `relink-kind-mismatch` = `to` is of another kind than its references need; CONFLICT
    /// `library-unavailable` (with `mount` when `to`'s mount cannot be read) · `root-generation-stale`. A file in a
    /// mount that cannot be read is not rewritten: it is in `skipped` with `library-unavailable` and its `mount`. A
    /// `skipped` row whose `path` is a mount's name means that mount could not be read at all: references inside it
    /// may remain (`fixed` covers the mounts that were read) — run the same relink again once it is back.
    #[effect(Write)]
    #[since(9)]
    "library.relink" => args LibraryRelinkArgs {
        from: String,
        to: String,
        /// The value `library.status` answered — refuses if a mount changed since. Unspecified = the current mounts.
        root_generation: Option<u64>,
    } -> ok LibraryRelinkOk {
        fixed: Vec<RelinkPairRow>,
        more: u32,
        written: Vec<String>,
        skipped: Vec<PathReasonRow>,
        stopped: Option<RelinkStopRow>,
        /// "Preset attached to new agents" as this call left it, when the same save changed it (re-pointed with the
        /// preset, or reset to the default by a detach); `null` = unchanged.
        new_agent_preset: Option<NewAgentPresetRow>,
    } errors [NOT_FOUND, CONFLICT];

    // ADR-0369
    // ADR-0409
    // ADR-0419: the five file writes take the launch deadline class — a copy across volumes can outlast the ordinary
    //   wait; `library.listTrash` is bounded by the read budget and stays ordinary.

    /// Moves `paths` into the folder `to_folder`, each keeping its name — on one volume a rename that never replaces,
    /// across volumes a copy whose original then goes into its own mount's trash. A taken name follows `on_conflict`
    /// (unspecified: that item's `conflict` `name-exists`); on one volume same-name folders merge entry by entry, across
    /// volumes they are refused (`crosses-volumes`). Every preset file that names a moved path is rewritten whole, then
    /// the agents are re-pointed — no confirmation, except when a referenced folder's lone marker (a skill's
    /// `SKILL.md`, a hook's `hooks.json`) leaves it, or a merge would leave a referenced skill or hook folder without it (an entry
    /// stays behind, the marker would take a keep-both name, or a `hooks.json` would land beside a `SKILL.md`): then
    /// nothing is applied and the answer is CONFLICT `hook-unconfirmed` when every folder referred to is a hook, else
    /// `skill-unconfirmed`, with `plan` (`presets`, `agents`), `plan_digest` and `forms` — repeat with `yes`
    /// (references kept) or `yes` + `detach_refs` + that `plan_digest` (references removed). Moving a well-known path
    /// of `built-in` away (or a folder holding one) asks the same way while something keys on it — CONFLICT
    /// `well-known-unconfirmed` (or the marker's code) with the plan's `default_slot` (agents whose Default slot is on),
    /// `new_agent_preset_unset` and `roles` (`priming`, `default-settings` — they stop until restored); these are never
    /// rewritten, so `yes` goes on (`forms` offers no `detach` when the call takes no such marker or merge). Answers one
    /// row per path in
    /// the order given (`items`), the old → new `mapping` the references followed (apply in order), the preset files
    /// `written` and `skipped` with why, the git working `trees` they lie in, the `agents` re-pointed, with `detach_refs`
    /// what the removed references named — `detached` (the marker files, by the path they had) and `detached_exact` (the
    /// folders they left: references to such a folder itself, not to what it still holds) —, and `stopped` when the reference fix stopped at a file it could not read or write, or
    /// at the agents: the items stay moved, and besides that file everything `unfixed` names still has the old path (
    /// `library.relink` the old path once it is cleared; with `detach_refs` take the lines out with `preset.remove`). INVALID_ARGUMENT `item-path-invalid` (`to_folder` is no
    /// library path or holds a dot or temp name) · `detach-refs-invalid` (`detach_refs` with no such marker or merge);
    /// CONFLICT `library-unavailable` · `skill-unconfirmed` · `hook-unconfirmed` · `well-known-unconfirmed` ·
    /// `root-generation-stale` (an unconfirmed or stale refusal met after
    /// copies across volumes also names them in `args.args.stagings`), or the
    /// agent store's refusal when it is read-only and agents would change. Can take long (a copy across volumes); after
    /// an answer that never came the outcome is unknown — do not repeat; read the destination after a pause.
    #[effect(Write)]
    #[since(9)]
    #[deadline(Launch)]
    "library.move" => args LibraryMoveArgs {
        /// Library paths of the items to move (a file, or a folder with everything in it).
        paths: Vec<String>,
        /// The library path of the folder they go into (it must exist).
        to_folder: String,
        /// Unspecified = a taken name is that item's conflict.
        on_conflict: Option<LibraryOnConflict>,
        /// Confirms a `skill-unconfirmed`, `hook-unconfirmed` or `well-known-unconfirmed` plan. Unspecified = false.
        yes: Option<bool>,
        /// With `yes` and `plan_digest`: removes the references the plan named. Unspecified = false.
        detach_refs: Option<bool>,
        /// The `plan_digest` the plan answered — required with `detach_refs`.
        plan_digest: Option<String>,
        /// The value `library.status` answered — refuses if a mount changed since. Unspecified = the current mounts.
        root_generation: Option<u64>,
    } -> ok LibraryMoveOk {
        items: Vec<MoveItemRow>,
        mapping: Vec<MovePairRow>,
        detached: Vec<String>,
        detached_exact: Vec<String>,
        written: Vec<String>,
        skipped: Vec<PathReasonRow>,
        trees: Vec<GitTreeRow>,
        agents: Vec<AgentRefRow>,
        stopped: Option<RelinkStopRow>,
        unfixed: Option<UnfixedRow>,
        /// "Preset attached to new agents" as this call left it, when the same save changed it (re-pointed with the
        /// preset, or reset to the default by a detach); `null` = unchanged.
        new_agent_preset: Option<NewAgentPresetRow>,
    } errors [CONFLICT];

    /// Renames the item `path` to `name` in its folder (a case-only rename too) — a move to a new name, answered as
    /// `library.move` answers (one row): a taken name is the row's `conflict` `name-exists` (nothing replaced), its own
    /// spelling is `skipped` `in-place`; references follow, and a referenced skill's `SKILL.md` or hook's `hooks.json`
    /// renamed so its folder is no skill or hook, or a well-known path renamed, asks first (`skill-unconfirmed`,
    /// `hook-unconfirmed` or `well-known-unconfirmed`, as `library.move`). Refusals as `library.move`, with `name` — not one valid name, or a dot or temp name:
    /// INVALID_ARGUMENT `item-path-invalid` — in place of `to_folder`.
    #[effect(Write)]
    #[since(9)]
    #[deadline(Launch)]
    "library.rename" => args LibraryRenameArgs {
        /// The library path of the item.
        path: String,
        /// Its new name (one name, no folder).
        name: String,
        /// Confirms a `skill-unconfirmed`, `hook-unconfirmed` or `well-known-unconfirmed` plan. Unspecified = false.
        yes: Option<bool>,
        /// With `yes` and `plan_digest`: removes the references the plan named. Unspecified = false.
        detach_refs: Option<bool>,
        /// The `plan_digest` the plan answered — required with `detach_refs`.
        plan_digest: Option<String>,
        /// The value `library.status` answered — refuses if a mount changed since. Unspecified = the current mounts.
        root_generation: Option<u64>,
    } -> ok LibraryRenameOk {
        // ★The fields must not differ by a character from `LibraryMoveOk`★ — the pairing destructures it
        //   (`library_commands/answers.rs`); field meanings: `library.move`.
        items: Vec<MoveItemRow>,
        mapping: Vec<MovePairRow>,
        detached: Vec<String>,
        detached_exact: Vec<String>,
        written: Vec<String>,
        skipped: Vec<PathReasonRow>,
        trees: Vec<GitTreeRow>,
        agents: Vec<AgentRefRow>,
        stopped: Option<RelinkStopRow>,
        unfixed: Option<UnfixedRow>,
        new_agent_preset: Option<NewAgentPresetRow>,
    } errors [CONFLICT];

    /// Copies `paths` into the folder `to_folder` — each keeps its name; copied into its own folder it takes the copy name (`a - Copy.md`, then `a - Copy (2).md` …, whatever
    /// `on_conflict` says). A taken name follows `on_conflict` (unspecified: that item's `conflict` `name-exists`); a
    /// same-name folder is never merged (`copy-merge-refused`). Each copy is made aside under a temp name and then put
    /// in place; nothing refers to a copy, so no reference changes. Answers one row per path in the order given; a copy
    /// that failed part-way names its staging in `args` (`staging_row` — it went into the trash —, or `staging` ·
    /// `staging_disk` · `staging_kept` when it stayed). INVALID_ARGUMENT `item-path-invalid` (as `library.move`);
    /// CONFLICT `library-unavailable` · `root-generation-stale` (met after copying:
    /// `args.args.stagings`). Can take long; after an answer that never came the outcome is unknown — do not repeat;
    /// read the destination after a pause.
    #[effect(Write)]
    #[since(9)]
    #[deadline(Launch)]
    "library.copy" => args LibraryCopyArgs {
        /// Library paths of the items to copy (the built-in mount's included).
        paths: Vec<String>,
        /// The library path of the folder the copies go into (it must exist).
        to_folder: String,
        /// Unspecified = a taken name is that item's conflict.
        on_conflict: Option<LibraryOnConflict>,
        /// The value `library.status` answered — refuses if a mount changed since. Unspecified = the current mounts.
        root_generation: Option<u64>,
    } -> ok LibraryCopyOk {
        items: Vec<CopyItemRow>,
    } errors [CONFLICT];

    /// Deletes `paths` into each one's own mount's trash (`.trash`, one bundle per mount per call — `library.listTrash`
    /// shows it, `library.restore` brings rows back). When preset files or agents refer to what goes, the first call
    /// applies nothing and answers CONFLICT `delete-unconfirmed` with `plan` (`presets` — the preset files listing a
    /// deleted path —, `agents`), `plan_digest` and `forms`: repeat with `yes` (references kept — they read as not
    /// found until a restore) or `yes` + `detach_refs` + that `plan_digest` (their lines and attachments removed). A
    /// well-known path of `built-in` that goes (or a folder holding one) adds `default_slot` (agents whose Default slot
    /// is on), `new_agent_preset_unset` (the setting is not set, so it keeps meaning the default preset) and `roles`
    /// (`priming`, `default-settings` — they stop until restored) to the plan; these are never rewritten. A plan
    /// that changed before the repeat answers the same CONFLICT with the fresh plan, nothing applied. Answers one row per
    /// path in the order given (`items`), and with `detach_refs` what the removed references named — `detached` (such a path
    /// and all under it) and `detached_exact` (the folder of a `SKILL.md` or `hooks.json` deleted alone: references to that
    /// folder itself, not to what it still holds) —, the preset files `written` and
    /// `skipped` with why, the `agents` changed and `stopped` when that fix stopped at a file it could not read or write,
    /// or at the agents: the items stay deleted, and besides that file everything `unfixed` names still refers to them —
    /// take those lines out with `preset.remove` and `agent.detachPreset`.
    /// CONFLICT `library-unavailable` · `delete-unconfirmed` · `root-generation-stale`, or the agent store's refusal
    /// when it is read-only and agents would change. Emptying the trash is not a command of this list.
    #[effect(Write)]
    #[since(9)]
    #[deadline(Launch)]
    "library.delete" => args LibraryDeleteArgs {
        /// Library paths of the items to delete (a file, or a folder with everything in it).
        paths: Vec<String>,
        /// Confirms a `delete-unconfirmed` plan. Unspecified = false.
        yes: Option<bool>,
        /// With `yes` and `plan_digest`: removes the references the plan named. Unspecified = false.
        detach_refs: Option<bool>,
        /// The `plan_digest` the plan answered — required with `detach_refs`.
        plan_digest: Option<String>,
        /// The value `library.status` answered — refuses if a mount changed since. Unspecified = the current mounts.
        root_generation: Option<u64>,
    } -> ok LibraryDeleteOk {
        items: Vec<DeleteItemRow>,
        detached: Vec<String>,
        detached_exact: Vec<String>,
        written: Vec<String>,
        skipped: Vec<PathReasonRow>,
        agents: Vec<AgentRefRow>,
        stopped: Option<RelinkStopRow>,
        unfixed: Option<UnfixedRow>,
        /// "Preset attached to new agents" as this call left it, when the same save changed it (re-pointed with the
        /// preset, or reset to the default by a detach); `null` = unchanged.
        new_agent_preset: Option<NewAgentPresetRow>,
    } errors [CONFLICT];

    /// What `library.delete` of the same `paths` would do as things stand — changes nothing, asks nothing. One row per path
    /// in the order given (`items`): `would` = `delete`, `skip` or `fail`, with the `reason` the delete would answer and who
    /// refers to that path (`plan`). Then the `plan` of the whole call — it names nothing = `library.delete` runs without
    /// `yes` — and the `plan_digest` that `library.delete` takes with `yes` and `detach_refs` for exactly these paths. A
    /// row's `plan` is `null` when nothing refers to the path, but also when that was not judged: a `skip` (the folder's
    /// row counts it) and a path refused before (one no delete takes, a mount that cannot be read). A path that is not
    /// there `fail`s and still names who refers to it: the delete asks about it too. Who refers comes from what Engram
    /// last read: after editing library files with your own tools, call `library.refresh` first. Only the delete tells
    /// whether the move into the trash succeeds (a file in use, no permission, a trash that cannot be used), and nothing
    /// is held for it: what changes after this answer is not in it. CONFLICT `library-unavailable` · `root-generation-stale`.
    // ADR-0581 decision 3
    #[effect(Read)]
    #[since(12)]
    "library.deletePlan" => args LibraryDeletePlanArgs {
        /// The library paths `library.delete` would be given.
        paths: Vec<String>,
        /// The value `library.status` answered — refuses if a mount changed since. Unspecified = the current mounts.
        root_generation: Option<u64>,
    } -> ok LibraryDeletePlanOk {
        items: Vec<DeletePlanItemRow>,
        plan: DeletePlanRow,
        plan_digest: String,
    } errors [CONFLICT];

    /// The trash of every registered mount, in mount order: its bundles by id (one per delete per mount), each with
    /// when it was deleted and its rows — `original` is where `library.restore` puts a row back and `restorable` says
    /// whether it can. A mount whose trash cannot be read is named with its `problem`, not waited for. Reads only.
    /// CONFLICT `library-unavailable` only from a daemon that runs no library.
    #[effect(Read)]
    #[since(9)]
    "library.listTrash" => args LibraryListTrashArgs {} -> ok LibraryListTrashOk {
        mounts: Vec<MountTrashRow>,
    } errors [CONFLICT];

    /// Restores trash `rows` (as `library.listTrash` lists them) to the same paths in the same mounts, making missing
    /// parent folders; nothing is ever overwritten — a taken name is that row's `conflict` `name-exists`, and with
    /// `keep_both` the row comes back as `name (2)`, `name (3)` … instead. Answers one row per given row in the order
    /// given. CONFLICT `library-unavailable` · `root-generation-stale`.
    #[effect(Write)]
    #[since(9)]
    #[deadline(Launch)]
    "library.restore" => args LibraryRestoreArgs {
        /// The trash rows to restore.
        rows: Vec<TrashAddressRow>,
        /// A taken name restores under the next free keep-both name. Unspecified = false.
        keep_both: Option<bool>,
        /// The value `library.status` answered — refuses if a mount changed since. Unspecified = the current mounts.
        root_generation: Option<u64>,
    } -> ok LibraryRestoreOk {
        items: Vec<RestoreItemRow>,
    } errors [CONFLICT];

    /// Copies the shipped original of a built-in file back over it: `path` must be a file Engram ships, at its path in
    /// `built-in` (else NOT_FOUND `no-shipped-original`). The file there, when it differs, goes to the built-in's trash
    /// first (`trashed`); the original then holds its name, so to get the edit back `library.restore` that row with
    /// `keep_both` true (it comes back as `name (2)` …). `restored` false = it already held the original, nothing done.
    /// INVALID_ARGUMENT `item-path-invalid` · `path-through-link`; CONFLICT `name-exists` (a folder is at the path —
    /// nothing moved) · `library-unavailable` (the shipped files cannot be read, or the built-in cannot be used) ·
    /// `trash-unusable` · `root-generation-stale` · `library-read-failed` · `library-write-failed` (`args.trashed`
    /// names where the replaced file went). After an answer that never came the outcome is unknown — do not repeat; read
    /// the file (`library.read`) and `library.listTrash` after a pause.
    // ADR-0515 decision 4
    #[effect(Write)]
    #[since(10)]
    #[deadline(Launch)]
    "library.restoreDefault" => args LibraryRestoreDefaultArgs {
        /// The built-in file, e.g. `built-in/presets/default.yaml`.
        path: String,
        /// The value `library.status` answered — refuses if a mount changed since. Unspecified = the current mounts.
        root_generation: Option<u64>,
    } -> ok LibraryRestoreDefaultOk {
        /// The file restored, spelled as shipped.
        path: String,
        /// Where the file it replaced went; `null` = nothing was there, or it already held the original.
        trashed: Option<TrashAddressRow>,
        restored: bool,
    } errors [NOT_FOUND, CONFLICT];

    /// Copies back every file Engram ships that has nothing at its path in `built-in` (deleted, moved away, or never
    /// copied — the files `library.status` counts in `deleted_defaults`); a file there, edited or not, is left as it is.
    /// Answers the paths copied back (`restored`) and the shipped paths with no file there that were not (`skipped`,
    /// with why: `name-exists` — a folder at the path, or a file where a folder of it goes —, `path-through-link`,
    /// `library-read-failed` — a name, or the shipped original, could not be read —, `library-write-failed`).
    /// CONFLICT `library-unavailable` (the shipped files cannot be read, or the built-in cannot be used) ·
    /// `root-generation-stale`. After an answer that never came the outcome is unknown — do not repeat; read
    /// `library.status` after a pause.
    // ADR-0515 decision 4
    #[effect(Write)]
    #[since(10)]
    #[deadline(Launch)]
    "library.restoreDeletedDefaults" => args LibraryRestoreDeletedDefaultsArgs {
        /// The value `library.status` answered — refuses if a mount changed since. Unspecified = the current mounts.
        root_generation: Option<u64>,
    } -> ok LibraryRestoreDeletedDefaultsOk {
        restored: Vec<String>,
        skipped: Vec<PathReasonRow>,
    } errors [CONFLICT];

    // ADR-0322 decision 1
    // ADR-0326 decision 4
    // ADR-0408
    // ADR-0419: shell only — named in `SHELL_ONLY`, so the daemon refuses it from every control route and leaves it out
    //   of the control route's list. Only the library screen may send it, from the user's gesture after the permanent-delete
    //   modal; no shell or webview command may wrap it — an agent reaches shell commands through `/control/call` relaying
    //   (ADR-0160).

    /// Removes trash rows for good — nothing goes to an OS Recycle Bin: `bundles` empties each bundle of exactly the rows
    /// the trash view listed for it (what it did not list stays, with the record), `rows` deletes single rows for good.
    /// Answers every addressed row (the bundles' rows in the order given, then `rows`) and every addressed bundle with
    /// its outcome; one that is not gone carries why. INVALID_ARGUMENT `nothing-to-empty` (neither `bundles` nor
    /// `rows`); CONFLICT `library-unavailable` only from a daemon that runs no library; UNSUPPORTED `shell-only` from
    /// any caller but the Engram app. Can take long; after an answer that never came, read the trash view again rather
    /// than resend.
    #[effect(Write)]
    #[since(9)]
    #[deadline(Launch)]
    "library.emptyTrash" => args LibraryEmptyTrashArgs {
        /// Empty-all: bundles, each with the rows the view listed for it.
        bundles: Option<Vec<ListedBundleArg>>,
        /// Permanent delete: single trash rows.
        rows: Option<Vec<TrashAddressRow>>,
    } -> ok LibraryEmptyTrashOk {
        rows: Vec<EmptiedRow>,
        bundles: Vec<EmptiedBundleRow>,
    } errors [CONFLICT, UNSUPPORTED];

    // ADR-0358
    // ADR-0384
    // ADR-0386
    // A preset edit rewrites the whole file (hand-written comments and layout are not kept) and answers the preset as
    //   committed. A path that is not a library path is INVALID_ARGUMENT `item-path-invalid`; a file that is not a
    //   preset, INVALID_ARGUMENT `wrong-kind` or the reader's code; a preset in a mount that cannot be read, CONFLICT
    //   `library-unavailable` with `mount` (ADR-0400 decision 6). A preset in the built-in mount `built-in` is edited like
    //   any other (ADR-0520 decision 1).

    /// A preset's entries with their state (a settings entry also with its file's backend fields, `fields`), its folder
    /// entries, the conflicts and problems a launch of it alone would meet, its edition `rev` and how many agents attach it. `path` = a library path or `built-in/presets/default.yaml`. NOT_FOUND
    /// `not-found`; INVALID_ARGUMENT `wrong-kind` (not a preset); CONFLICT `library-unavailable` (with `mount` when the
    /// preset's mount cannot be read).
    #[effect(Read)]
    #[since(9)]
    "preset.get" => args PresetGetArgs {
        path: String,
    } -> ok PresetGetOk {
        // ★The fields must not differ by a character from `PresetView`★ — the pairing is `From<PresetView>`
        //   (destructuring); field meanings: `PresetView`.
        path: String,
        rev: String,
        description: Option<String>,
        presets: Vec<PresetEntryRow>,
        instructions: Vec<PresetEntryRow>,
        skills: Vec<PresetEntryRow>,
        hooks: Vec<PresetEntryRow>,
        settings: Vec<PresetEntryRow>,
        folders: Vec<FolderRow>,
        conflicts: Vec<ProblemRow>,
        problems: Vec<ProblemRow>,
        notices: Vec<LaunchNoticeRow>,
        agents: u32,
    } errors [NOT_FOUND, CONFLICT];

    /// Judges a draft of the preset's lists as `preset.save` would, without writing: the folders it would list, the
    /// conflicts and problems a launch of it would meet, and `save_refuses` = a save of this draft would be refused
    /// (each mismatch is a `broken` problem with `args` `{path, list}`). A list omitted = the file's list stays, judged
    /// as it is. `candidates` = also judge adding each candidate alone to the draft (one of the two: `section` = every
    /// library item of that kind, the answer listing only the blocked; `paths` = one row per path, with its kind): blocked
    /// `preset-cycle` or `skill-name-conflict` when the draft with it would show a cycle or a skill-name conflict (per
    /// harness) the draft alone does not — stricter than `preset.add`, which judges no conflict.
    /// INVALID_ARGUMENT for `candidates` with neither or both, a `section` other than presets · skills, or more than 512
    /// `paths`. An entry carrying the tag under its old key refuses the whole call, INVALID_ARGUMENT `tag-key-renamed`
    /// `{list, index, key, fix}`. CONFLICT
    /// `library-unavailable` (with `mount` when the preset's mount cannot be read).
    #[effect(Read)]
    #[since(9)]
    "preset.check" => args PresetCheckArgs {
        path: String,
        /// Each list omitted = the file's list stays as it is.
        // ADR-0420
        // ADR-0523
        presets: Option<Vec<PresetEntryArg>>,
        instructions: Option<Vec<PresetEntryArg>>,
        skills: Option<Vec<PresetEntryArg>>,
        hooks: Option<Vec<PresetEntryArg>>,
        settings: Option<Vec<PresetEntryArg>>,
        folders: Option<Vec<String>>,
        // ADR-0524 d5
        candidates: Option<PresetCheckCandidates>,
    } -> ok PresetCheckOk {
        save_refuses: bool,
        folders: Vec<FolderRow>,
        conflicts: Vec<ProblemRow>,
        problems: Vec<ProblemRow>,
        /// The candidates' verdicts; empty when none were asked.
        candidates: Vec<PresetCandidateRow>,
    } errors [CONFLICT];

    /// Adds `items` (each into the list of its kind, `harness` for all of them) or absolute `folders` — one of the two —
    /// after the `after` entry (else at the end). Applies what it can: each item it cannot add is in `skipped` with why
    /// (`not-found`, `wrong-kind`, `already-present`, `preset-cycle`, a harness id it does not take …). A bad folder
    /// refuses the whole call, INVALID_ARGUMENT `preset-folders-refused` naming each. NOT_FOUND `not-found` = no such
    /// preset file; CONFLICT `library-unavailable` · `root-generation-stale` ·
    /// `library-write-failed`.
    #[effect(Write)]
    #[since(9)]
    "preset.add" => args PresetAddArgs {
        path: String,
        items: Option<Vec<String>>,
        /// With `items` only. Unspecified = every harness.
        harness: Option<String>,
        folders: Option<Vec<String>>,
        after: Option<String>,
        /// The value `library.status` answered — refuses if a mount changed since. Unspecified = the current mounts.
        root_generation: Option<u64>,
    } -> ok PresetAddOk {
        /// What was added (folders normalized).
        applied: Vec<String>,
        skipped: Vec<SkippedRow>,
        view: PresetView,
    } errors [NOT_FOUND, CONFLICT];

    /// Removes `items` (every entry of each, in every list) or `folders` — one of the two; removing what is not there
    /// changes nothing. Answers the preset after the change. NOT_FOUND `not-found` = no such preset file; CONFLICT
    /// `library-unavailable` · `root-generation-stale` · `library-write-failed`.
    #[effect(Write)]
    #[since(9)]
    "preset.remove" => args PresetRemoveArgs {
        path: String,
        items: Option<Vec<String>>,
        folders: Option<Vec<String>>,
        /// The value `library.status` answered — refuses if a mount changed since. Unspecified = the current mounts.
        root_generation: Option<u64>,
    } -> ok PresetRemoveOk {
        // ★The fields must not differ by a character from `PresetView`★ (`From<PresetView>`).
        path: String,
        rev: String,
        description: Option<String>,
        presets: Vec<PresetEntryRow>,
        instructions: Vec<PresetEntryRow>,
        skills: Vec<PresetEntryRow>,
        hooks: Vec<PresetEntryRow>,
        settings: Vec<PresetEntryRow>,
        folders: Vec<FolderRow>,
        conflicts: Vec<ProblemRow>,
        problems: Vec<ProblemRow>,
        notices: Vec<LaunchNoticeRow>,
        agents: u32,
    } errors [NOT_FOUND, CONFLICT];

    /// Puts one `section` (`presets` | `instructions` | `skills` | `hooks` | `settings` | `folders` — another word is
    /// INVALID_ARGUMENT) in `order` — every entry `preset.get` shows in it, each once (a duplicate as often as it is
    /// listed), else INVALID_ARGUMENT `reorder-order-mismatch` with the expected order in `args`. `base_rev` = the `rev` you
    /// read; CONFLICT `rev-mismatch` = the file changed since (read it again). NOT_FOUND `not-found`; CONFLICT
    /// `library-unavailable` · `root-generation-stale` · `library-write-failed`.
    #[effect(Write)]
    #[since(9)]
    "preset.reorder" => args PresetReorderArgs {
        path: String,
        /// `presets` | `instructions` | `skills` | `hooks` | `settings` | `folders` — the preset file's own keys;
        /// another word is INVALID_ARGUMENT.
        section: String,
        order: Vec<String>,
        base_rev: String,
        /// The value `library.status` answered — refuses if a mount changed since. Unspecified = the current mounts.
        root_generation: Option<u64>,
    } -> ok PresetReorderOk {
        // ★The fields must not differ by a character from `PresetView`★ (`From<PresetView>`).
        path: String,
        rev: String,
        description: Option<String>,
        presets: Vec<PresetEntryRow>,
        instructions: Vec<PresetEntryRow>,
        skills: Vec<PresetEntryRow>,
        hooks: Vec<PresetEntryRow>,
        settings: Vec<PresetEntryRow>,
        folders: Vec<FolderRow>,
        conflicts: Vec<ProblemRow>,
        problems: Vec<ProblemRow>,
        notices: Vec<LaunchNoticeRow>,
        agents: u32,
    } errors [NOT_FOUND, CONFLICT];

    /// Sets the harness of `items` in instructions, skills and hooks (`harness` unspecified = every harness); an entry
    /// still carrying the tag under its old key loses that key. Applies what it can: an item the preset does not list,
    /// or lists only in presets or settings, is in `skipped`. An unknown harness id refuses the whole call,
    /// INVALID_ARGUMENT `harness-tag-unknown`. NOT_FOUND `not-found`; CONFLICT `library-unavailable` ·
    /// `root-generation-stale` · `library-write-failed`.
    #[effect(Write)]
    #[since(10)]
    "preset.setHarness" => args PresetSetHarnessArgs {
        path: String,
        items: Vec<String>,
        harness: Option<String>,
        /// The value `library.status` answered — refuses if a mount changed since. Unspecified = the current mounts.
        root_generation: Option<u64>,
    } -> ok PresetSetHarnessOk {
        applied: Vec<String>,
        skipped: Vec<SkippedRow>,
        view: PresetView,
    } errors [NOT_FOUND, CONFLICT];

    /// Replaces each list given with the draft's, all or nothing; a list omitted stays as it is. In a list given, an
    /// entry the reader cannot model stays at its index, the given entries fill the other places, and one past the new
    /// end goes to the end. Any mismatch (not a path, an unknown harness id, one item twice in a list, an item of
    /// another kind, a cycle, a relative folder …) refuses the whole save, INVALID_ARGUMENT `preset-save-refused`
    /// listing each; an entry carrying the tag under its old key refuses it first, INVALID_ARGUMENT `tag-key-renamed`
    /// `{list, index, key, fix}`. A missing item is allowed. `base_rev` (optional) = the `rev` you read; CONFLICT `rev-mismatch` = the file changed since.
    /// NOT_FOUND `not-found`; CONFLICT `library-unavailable` · `root-generation-stale` ·
    /// `library-write-failed`.
    #[effect(Write)]
    #[since(9)]
    // A non-list argument added here must be added to the shell's `RESERVED_FIELDS` too (`src-tauri/src/preset_drafts/admission.rs`),
    //   or a draft field could carry it into the save.
    "preset.save" => args PresetSaveArgs {
        path: String,
        /// Each list omitted = the file's list stays as it is.
        // ADR-0420
        // ADR-0523
        presets: Option<Vec<PresetEntryArg>>,
        instructions: Option<Vec<PresetEntryArg>>,
        skills: Option<Vec<PresetEntryArg>>,
        hooks: Option<Vec<PresetEntryArg>>,
        settings: Option<Vec<PresetEntryArg>>,
        folders: Option<Vec<String>>,
        base_rev: Option<String>,
        /// The value `library.status` answered — refuses if a mount changed since. Unspecified = the current mounts.
        root_generation: Option<u64>,
    } -> ok PresetSaveOk {
        // ★The fields must not differ by a character from `PresetView`★ (`From<PresetView>`).
        path: String,
        rev: String,
        description: Option<String>,
        presets: Vec<PresetEntryRow>,
        instructions: Vec<PresetEntryRow>,
        skills: Vec<PresetEntryRow>,
        hooks: Vec<PresetEntryRow>,
        settings: Vec<PresetEntryRow>,
        folders: Vec<FolderRow>,
        conflicts: Vec<ProblemRow>,
        problems: Vec<ProblemRow>,
        notices: Vec<LaunchNoticeRow>,
        agents: u32,
    } errors [NOT_FOUND, CONFLICT];

    /// The harness ids a preset line can be tagged with (`preset.setHarness` `harness`, the `harness` of a preset
    /// entry) — the ids the creation doors accept now, built-in first.
    // ADR-0367
    // ADR-0441
    #[effect(Read)]
    #[since(10)]
    "preset.harnessTags" => args PresetHarnessTagsArgs {}
        -> ok PresetHarnessTagsOk {
            tags: Vec<String>,
        } errors [];

    /// What a folder entry would load: the absolute `folder` normalized (`path`, `null` = not absolute), why
    /// `preset.add` would refuse it (`refused`), and per harness (`harness`, unspecified = every one) and mode (`mode`,
    /// unspecified = both) what that harness loads from it. `truncated` = the listing stopped at its cap, `skipped` =
    /// entries it could not read, `unlisted` = why a folder that exists could not be listed. Reads only.
    /// INVALID_ARGUMENT `harness-tag-unknown`; CONFLICT `library-unavailable` only from a daemon that runs no library.
    // ADR-0341
    #[effect(Read)]
    #[since(9)]
    "preset.previewFolder" => args PresetPreviewFolderArgs {
        folder: String,
        harness: Option<String>,
        mode: Option<AgentModeWord>,
    } -> ok PresetPreviewFolderOk {
        path: Option<String>,
        refused: Option<PreviewRefusalRow>,
        loads: Vec<PreviewLoadRow>,
        truncated: bool,
        skipped: Vec<String>,
        unlisted: Option<String>,
    } errors [CONFLICT];

    // ADR-0384
    // ADR-0386
    // An agent-preset edit answers the agent's presets as committed. `target` = the agent's name or id (NOT_FOUND /
    //   CONFLICT with candidates when it points at none or several); NOT_FOUND `not-found` `{agent}` = the agent was
    //   deleted meanwhile; INTERNAL `profile-edit-unavailable` = this daemon cannot write agents' presets.

    /// An agent's presets: the Default slot, the attached presets, its working folder and why it is locked, its harness
    /// and mode, `base_rev`, and the folders, conflicts, problems and notices a launch would meet — it leaves out the
    /// `missing` problem rows (and the `library_unavailable` row of a library mount that is not registered or not
    /// there) and refuses on the others.
    #[effect(Read)]
    #[since(9)]
    "agent.presets" => args AgentPresetsArgs {
        target: String,
    } -> ok AgentPresetsOk {
        // ★The fields must not differ by a character from `AgentPresetsView`★ — the pairing is
        //   `From<AgentPresetsView>` (destructuring); field meanings: `AgentPresetsView`.
        agent_id: String,
        name: String,
        default_preset: bool,
        presets: Vec<String>,
        cwd: String,
        workspace_lock: Option<String>,
        harness: String,
        mode: AgentOutputFormat,
        base_rev: String,
        takes_presets: bool,
        folders: Vec<AgentFolderRow>,
        conflicts: Vec<ProblemRow>,
        problems: Vec<ProblemRow>,
        notices: Vec<LaunchNoticeRow>,
    } errors [NOT_FOUND, CONFLICT];

    /// Per agent, what launching it now would meet from its presets — resolved as a launch resolves them (the mounts
    /// they reach, folder entries, links of not-found rows), without the working-folder and command-line checks
    /// (`agent.launchBlocks`) — and the rows only a launch finds (those two checks, a folder entry or library file it could
    /// not read, a harness that did not answer) that its last launch was refused with, whoever asked for it
    /// (`last_refusal`, less those in `reasons`; kept in memory until a launch of it starts a process or fails for another
    /// reason — other than a mount that cannot be read, where most of these are not checked —, or the daemon restarts; `agent.setWorkspace` to another folder drops the working-folder rows). `severity` = `blocked` (a launch would be refused — `reasons`, the launch refusal's rows — or
    /// `last_refusal` is not empty) | `warning` (only rows a launch skips —
    /// `skipped` — or what its backend and mode leave out — `omissions`, e.g. a codex terminal agent's instructions and
    /// skills) | `none`. `takes_presets` false = its backend takes no preset (`reasons`, `skipped` and `omissions`
    /// empty). CONFLICT `library-unavailable` only from a daemon that runs no library.
    // ADR-0387
    #[effect(Read)]
    #[since(10)]
    "agent.rosterSummary" => args AgentRosterSummaryArgs {}
        -> ok AgentRosterSummaryOk {
            agents: Vec<RosterSummaryRow>,
        } errors [CONFLICT];

    /// The launch check of `target` without launching: the reasons a start would be refused now — the rows of the
    /// launch refusal (`agent.spawn` `args.reasons`), the working-folder and command-line checks included; empty = this
    /// check found no block. It runs on a read's shorter budget, not a launch's, so a slow folder or share can answer a
    /// timeout a real start would wait out — a real start may differ. Prepares and starts nothing. CONFLICT `library-unavailable` only from a daemon that runs no
    /// library.
    // ADR-0361
    #[effect(Read)]
    #[since(10)]
    "agent.launchBlocks" => args AgentLaunchBlocksArgs {
        target: String,
    } -> ok AgentLaunchBlocksOk {
        agent_id: String,
        name: String,
        reasons: Vec<ProblemRow>,
    } errors [NOT_FOUND, CONFLICT];

    /// Attaches `presets` (library presets; `built-in/presets/default.yaml` turns the Default slot on) after the `after` preset in
    /// call order (else at the end). Applies what it can: each one it cannot attach is in `skipped` with why
    /// (`not-found`, `wrong-kind`, `already-present`, `item-path-invalid`). CONFLICT `library-unavailable` (a library
    /// preset named while the library cannot be read — with `mount` when that preset's mount cannot be read) ·
    /// `root-generation-stale` applies nothing.
    #[effect(Write)]
    #[since(9)]
    "agent.attachPreset" => args AgentAttachPresetArgs {
        target: String,
        presets: Vec<String>,
        after: Option<String>,
        /// The value `library.status` answered — refuses if a mount changed since. Unspecified = the current mounts.
        root_generation: Option<u64>,
    } -> ok AgentAttachPresetOk {
        applied: Vec<String>,
        skipped: Vec<SkippedRow>,
        view: AgentPresetsView,
    } errors [NOT_FOUND, CONFLICT];

    /// Detaches `presets` (every attached entry of each; `built-in/presets/default.yaml` turns the Default slot off — CONFLICT
    /// `default-preset-detach` unless `yes`). Detaching what is not attached changes nothing; an entry that is not a
    /// library path is matched by its exact text, and one that matches nothing refuses, INVALID_ARGUMENT
    /// `item-path-invalid`. CONFLICT `root-generation-stale`.
    #[effect(Write)]
    #[since(9)]
    "agent.detachPreset" => args AgentDetachPresetArgs {
        target: String,
        presets: Vec<String>,
        /// Confirms turning the Default slot off. Unspecified = false.
        yes: Option<bool>,
        /// The value `library.status` answered — refuses if a mount changed since. Unspecified = the current mounts.
        root_generation: Option<u64>,
    } -> ok AgentDetachPresetOk {
        // ★The fields must not differ by a character from `AgentPresetsView`★ (`From<AgentPresetsView>`).
        agent_id: String,
        name: String,
        default_preset: bool,
        presets: Vec<String>,
        cwd: String,
        workspace_lock: Option<String>,
        harness: String,
        mode: AgentOutputFormat,
        base_rev: String,
        takes_presets: bool,
        folders: Vec<AgentFolderRow>,
        conflicts: Vec<ProblemRow>,
        problems: Vec<ProblemRow>,
        notices: Vec<LaunchNoticeRow>,
    } errors [NOT_FOUND, CONFLICT];

    /// Puts the attached presets in `order` — every entry `agent.presets` shows, each once (a duplicate as often as it
    /// is attached), else INVALID_ARGUMENT `reorder-order-mismatch` with the expected order in `args`. `base_rev` = the
    /// `base_rev` you read; CONFLICT `rev-mismatch` = the attachments changed since (read them again). The Default slot
    /// is untouched. CONFLICT `root-generation-stale`.
    #[effect(Write)]
    #[since(9)]
    "agent.reorderPresets" => args AgentReorderPresetsArgs {
        target: String,
        order: Vec<String>,
        base_rev: String,
        /// The value `library.status` answered — refuses if a mount changed since. Unspecified = the current mounts.
        root_generation: Option<u64>,
    } -> ok AgentReorderPresetsOk {
        // ★The fields must not differ by a character from `AgentPresetsView`★ (`From<AgentPresetsView>`).
        agent_id: String,
        name: String,
        default_preset: bool,
        presets: Vec<String>,
        cwd: String,
        workspace_lock: Option<String>,
        harness: String,
        mode: AgentOutputFormat,
        base_rev: String,
        takes_presets: bool,
        folders: Vec<AgentFolderRow>,
        conflicts: Vec<ProblemRow>,
        problems: Vec<ProblemRow>,
        notices: Vec<LaunchNoticeRow>,
    } errors [NOT_FOUND, CONFLICT];
}

/// Commands that **move the input** of a live agent — the common entry looks at the input lease (`check_input`) first.
///
/// ★Kept here rather than as a declaration-macro field★ — a marker on `CommandSpec` would make the command crate know the domain of input leases. Every name must be a `Write` declaration of this block (a test measures it).
/// The query (`agent.listQueuedInputs`) is a read and skips the lease; interrupt (`agent.interrupt`) is included, like WS `Interrupt`.
// ADR-0231
// ADR-0237
pub const INPUT_AFFECTING: &[&str] = &["agent.cancelQueuedInput", "agent.interrupt"];

/// Commands only the shell runs — the daemon's one entrance refuses them from a caller with no connection (every control
/// route) and the control route's command list omits them; WS `ListCommands`, the bindings and the schema keep them (the
/// shell finds them there).
///
/// ★Kept here rather than as a declaration-macro field★, as [`INPUT_AFFECTING`]. Every name must be a `Write` declaration
/// of this block outside the `agent` family (`/control/agent` builds only `agent.<verb>` names; a test measures both).
// ADR-0322 decision 1
// ADR-0419
pub const SHELL_ONLY: &[&str] = &["library.emptyTrash"];

#[cfg(test)]
mod tests;
