//! `engram-fake-acp` — a script-driven ACP v1 agent for tests. It speaks JSON-RPC 2.0 lines on stdio through the bridge's own
//!   `acp/rpc` and `acp/schema` (compiled in by `#[path]`, `acp.rs`) and does exactly what its script says. Test-only:
//!   `required-features` keeps it out of every release build (the agent's `test-support`; the daemon compiles the same
//!   source as `engram-daemon-fake-acp` under `test-harness`). Children are started with `std::process` — no shell, no OS
//!   branch.
//!
//! Run: `engram-fake-acp <script.json>`, or with no argument the path in `ENGRAM_FAKE_ACP_SCRIPT`. Exit: 0 at stdin EOF
//!   after `on_eof`; the code of an `exit` action; 2 = a bad script or an action it cannot carry out (reason on stderr),
//!   a plan child's failure included; 3 = stdout closed; `crash` = the status Windows gives an aborted process (0xC0000409), without a fault.
//!
//! Script — one JSON object; unknown keys are refused:
//! - `on_start`: actions run before stdin is read. `stop_reading`: `<ms>` | `"forever"` — then wait this long before the
//!   first read (a peer that never reads).
//! - `rules`: `[{"on": <method>, "nth": <n>?, "stop_reading": <ms> | "forever"?, "actions": [...]}]`. Each incoming request
//!   or notification takes the first rule whose `on` is its method and whose `nth` (1-based) is its occurrence among the
//!   messages of that method (absent = any). The rule's actions run on a thread of their own, so a rule that waits does not
//!   hold back the next message; its `stop_reading` stops the reader right after this message (lines it already buffered
//!   wait too). Output order across rules follows thread scheduling — order with `wait_for` when it matters. A `wait_for` /
//!   `wait_answers` in `on_start`, in `on_eof` or after a `"forever"` stall is never met.
//! - `unmatched`: `"error"` (default — an unmatched request gets `-32601`) | `"ignore"` (no answer). Unmatched
//!   notifications are ignored.
//! - When stdin ends, the rules still running finish first (a `wait_for` / `wait_answers` not met by then ends its rule), so a
//!   reply scripted before the EOF still goes out; then `on_eof` runs and the fake exits 0. A client that closes stdin must
//!   keep reading stdout: a rule blocked writing to a full, unread stdout holds the fake open.
//! - `record`: a file path; every incoming line is appended as `{"n": <k>, "msg": <message>}` — the answers to the fake's own
//!   requests included. Every value under a `headers` or `env` key (where an MCP server entry carries the bearer) is written
//!   as `"<redacted>"`, and so is any later occurrence of such a value (or of the token of a `<scheme> <token>` value)
//!   anywhere in a recorded line — inside string values and object keys (a key that collides after that gets `#2`, `#3`, …);
//!   a line that is not JSON is recorded as `{"n", "raw_bytes"}`.
//!
//! Actions — `{"do": <name>, ...}`:
//! - `respond {result, to?}` | `error {code, message, data?, to?}` — answer the triggering request, or with `to: <method>` the
//!   oldest unanswered request of that method (e.g. the prompt, from a `session/cancel` rule). `message` takes the values
//!   below too; a non-string result is written as JSON text.
//! - `update {update, session?}` — a `session/update`; its `sessionId` = `session`, else the trigger's `params.sessionId`,
//!   else the last `sessionId` the fake answered with.
//! - `notify {method, params?}`; `request {method, params?, count?, id?}` — `count` (default 1) requests, numbered from 1 unless
//!   `id` is given; their answers arrive as incoming lines (`record`).
//! - `wait_answers {count}` — until that many answers to the fake's requests have arrived in all; `wait_for {method, count?}`
//!   — until that many (default 1) messages of `method` have arrived in all; `wait_file {path}` — until a file exists at `path`
//!   (a gate the test opens).
//! - `stderr {text}` — one line on stderr (values allowed; a non-string is written as JSON).
//! - `sleep {ms}`; `exit {code?}`; `crash`; `write {raw}` — text to stdout as given (malformed or partial lines).
//! - `claim {path, then?, otherwise?}` — creates the file at `path` if it does not exist yet and runs `then`; when it exists
//!   (another run of the fake, or an earlier action, created it) runs `otherwise`. Tells a restarted adapter from the first.
//! - `spawn {tag, program?, args?, plan?, note?}` — `program` with `args`, or this binary as a plan child: `plan` =
//!   `{"sleep_ms": <ms>, "children": [<spawn spec without do>...]}` — it starts its children, reports them, sleeps, exits;
//!   `note` = words added to its command line and ignored (a command line that names a CLI; refused with `program`). A
//!   program child gets null stdio; a plan child gets null stdin, a pipe to its parent for the report, and the fake's stderr
//!   (its failure reasons). A plan child that ends before its report is done fails the spawn. Every process started,
//!   descendants included, is reported on stderr as `fake-acp: pid <tag> <pid> <start>` and to `$pid`; `<start>` is
//!   its start time as `platform::process::process_start` reads it, taken by the process that spawned it while it still holds
//!   the child (so the pid cannot have been reused), or `-` when it could not be read.
//!   A child can still hold the client's pipes: on Windows it inherits the fake's own stdio handles (std spawns with handle
//!   inheritance on), so the client's stdout EOF can come only once the fake's children have ended too. Plan children share the
//!   fake's stderr on every platform, so the client's stderr EOF waits for live plan children everywhere.
//! - `try_spawn {tag, program, args?}` — `spawn` of a program child whose failure is reported on stderr as
//!   `fake-acp: spawn failed <tag>: <reason>` instead of ending the fake (a child ended while it is being created).
//!
//! Values — anywhere in a payload:
//! - `{"$echo": <JSON pointer>, "from": <method>?}` — the value at that pointer in the triggering message, or in the latest
//!   incoming message of `from`; null when absent. Echoes what the client sent (an issued token) into a payload.
//! - `{"$pid": <tag>}` — a spawned process's pid; `{"$concat": [...]}` — the parts as one string, non-strings as JSON.
// ADR-0475
// `clippy --all-targets` compiles a bin in test mode even with `test = false`, and the `acp/` files this bin includes carry
//   the lib's unit tests, which need the lib's test helpers — so in test mode the bin is empty.
#![cfg(not(test))]

mod acp;
mod fake;

fn main() -> std::process::ExitCode {
    fake::main()
}
