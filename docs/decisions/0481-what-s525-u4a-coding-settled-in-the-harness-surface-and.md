# ADR-0481: What S52.5 U4a coding settled in the harness surface and session ids

- Status: Accepted (2026-12-09, basis: S52.5 unit U4a code review — deep, Claude lead + Claude risk-axis (native-path regression) + Codex, 3 fix rounds, all PASS (one Codex finding withdrawn on follow-up); QA full regression, the claude, codex and real-host runtime lanes and four GUI scenes PASS)
- Related: ADR-0475 (decisions 2, 4, 8, 9, 21) · ADR-0209 · ADR-0004 · ADR-0398

## Context
U4a added the agent-crate side of the harness surface for ACP chat and moved session ids from `Uuid` to the opaque `SessionId` of ADR-0475 decision 9. Review showed that an opaque id must not leak into the native claude/codex paths, which name sessions by UUID and pass them on a command line, and that the ACP contract has to be enforced in one place rather than trusted per harness.

## Decision
1. **The harness surface.** `AgentHarness` gains `TransportShape::Acp`, `runtime_requirement`, `chat_precheck`, `chat_launch`, `chat_declarations` (token mapping, first-turn evidence) and `link_guest` (in place of the TRD's separate `permission_answer` / `usage_from_meta`); both mail axes take the launch. Defaults keep today's answers.
2. **The ACP contract lives in the wrapper** (`backend/mod.rs`): for an ACP launch, `declares_link` is true, `assigns_session_id` is false (the manager never mints an id the adapter did not give) and `can_resume_stored_session` is true, whatever the harness answers.
3. **Native paths stay UUID-only.** The claude session file, the pid-json observers and the claude argv accept only a UUID and use its canonical hyphenated lowercase form; a stored non-UUID claude id fails the spawn with a reason that does not repeat the id. The held-file path hands a guest only a canonical non-nil UUID.
4. **Two nil readings.** UUID-only paths read any `Uuid` spelling of nil as "no session"; an ACP launch never applies a nil reading — any usable opaque id is a real session.
5. **`CommandSpec.env_remove`** is applied before the spec's own environment on both spawn paths; a PTY's TERM/COLORTERM default is skipped when the spec removes that key, compared by the OS's key rule (`platform::env::env_key_eq`).
6. **The runtime port** is `AdapterRuntime` (`launch`, `retry`, `subscribe`, `dead`) with `NoRuntime`; until U6, an adapter that is not ready fails the spawn with the store's state. The runtime gate runs after the reservation and running check.
7. **The manager's ACP branch** (`manager/acp_launch.rs`) calls `chat_launch` and `acp::open`, signals the handshake hold after the turn table registers the session and before it becomes visible, and takes the attach watch and runtime through `with_attach_watch` / `with_runtime` (stand-ins until U4b).
8. **No wire change.** The protocol already carried session ids as strings, so no ts binding or `PROTOCOL_VERSION` change.

## Rejected alternatives
- Letting native paths accept any `SessionId` — a non-UUID id from the session file would reach `claude --resume` through `cmd.exe /c` unescaped (review). [review]
- One exact-string nil reading for every path — the native codex terminal lost a new session id when a non-hyphenated nil was stored (review). [review]
- Trusting each harness's `assigns_session_id` / `can_resume_stored_session` for ACP — a harness answering the old way would make the manager mint an id or go Fresh (review). [review]

## Rationale
Each decision closed a review finding with a triggering path. QA: full regression (7880 workspace tests), both live lanes, the real-host runtime lane, mutations on the session-id bound and the TERM default skip caught, and GUI scenes including a claude chat that resumed its stored session after a daemon restart.

## Consequences / invariants
- U4b implements the daemon's `McpAttachWatch` and `AdapterRuntime` and `PluginHarness` chat, and reports `capabilities().session.resume` true for an ACP chat launch.
- U5 checks the built-in claude guest's terminal argv for a non-UUID id.
- The manager's `continues_conversation` cannot know that a held-file harness treats a stored non-UUID id as no resume (only reachable by a hand edit or an ACP id on a held-file terminal profile).
