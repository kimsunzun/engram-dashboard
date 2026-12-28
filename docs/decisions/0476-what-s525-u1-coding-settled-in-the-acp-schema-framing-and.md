# ADR-0476: What S52.5 U1 coding settled in the ACP schema, framing and mapper

- Status: Accepted (2026-12-09, basis: S52.5 unit U1 code review — full, Claude lead + Codex cross-family, 4 fix rounds, both PASS; QA full regression PASS) · partly replaced by ADR-0565 (decision 10 the replay end)
- Related: ADR-0475 (the ACP bridge — these settle details under its decisions 1 and 10) · ADR-0241 (Refused attribution, amended in U7) · Amended by ADR-0565 (decision 10 the replay end)

## Context
Unit U1 added `acp/{schema,rpc,map}.rs` in the agent crate (ADR-0475 decisions 1 and 10). The TRD left several details open, and code review raised others: the adapter is a peer whose strings reach our ring, logs and Debug prints, and the bearer we issue can come back inside its payloads. Later units (the link in U2, the frontend in U5) must keep the rules below, and some of them cannot be read off the code alone.

## Decision
1. **Debug rule for `acp/`.** No type in `acp/` that holds a peer-controlled string or JSON value, or a secret, derives `Debug`. Its hand-written `Debug` prints only kind names, byte lengths, counts, numeric ids and the ACP method names we know (`schema::method::ALL`; anything else prints as a length). String ids print as `text(len=N)`. New `acp/` types follow it (helpers `Len`, `MethodName`, `Shape`, `opaque_debug!` in `acp/mod.rs`).
2. **Peer ids are bounded by a surrogate, not dropped.** A tool-call or message id over 128 bytes, or one that starts with `h:`, is replaced by `h:` + 16 hex digits of the SHA-256 of the whole id (`map::bounded_id`); other ids are kept as written. The same peer id always maps to the same surrogate, so a call, its updates, its text and its result still link up. The link keys its refused set with `bounded_id`, and the mapper asks the refused set with the bounded id.
3. **Exact issued secrets are redacted before the pattern masker.** The mapper's error text replaces the exact secret values the link hands it (`Mapper::with_secrets`) with `***`, then runs `mask_secrets`, then cuts to 1024 characters. A bare bearer has no `Bearer` prefix for the pattern masker to find.
4. **A late prompt response maps to usage only.** After the synthetic end of a cancelled turn, the prompt response emits at most a `Usage`; a thinking block still open is discarded, not drawn.
5. **Tool text replaces.** ACP replaces a tool call's content on each update, so the mapper hands out the whole current text (`Mapped.tool_text`); present-but-empty content clears it, omitted content leaves it. The U5 frontend must replace, not append.
6. **An unreadable usage shape loses only the usage.** `PromptResponse.usage` reads as `Tokens` or `Unreadable`; an unreadable shape emits no usage event and the turn still ends.
7. **A malformed response keeps its id.** `LineError::MalformedResponse { id, why }` (and `MalformedRequest` for a bad request) carry the id and no peer content, so the link can fail that one request.
8. **Capabilities are objects.** `sessionCapabilities.resume` / `systemPrompt` / `additionalDirectories` count as advertised only when the value is a JSON object; the object is kept as sent.
9. **Caps.** A line over 4 MiB is dropped (`Piece::Overflow`); a text field is cut to 64K characters; a JSON payload over 256 KiB becomes `{"truncated":true,"bytes":N}`.
10. **Thinking closes before a bubble and at replay end.** `Mapper::live_user_bubble` closes an open thinking block first; `Mapper::finish_replay` closes the block a load replay left open.

## Rejected alternatives
- Dropping ids over 128 bytes (the codex decoder's rule) — a valid 129-byte id would lose its tool text and its Failed/Refused result (review). [review]
- Keeping only booleans for capabilities — loses the capability object (e.g. its `_meta`) on a round trip (review). [review]
- Fixing Debug leaks type by type — the same class came back in the next review round; one module rule closes it. [review]
- Emitting the late thinking block as thought rows — the TRD maps a late response to usage only, and the rows would be drawn after the synthetic end. [review]

## Rationale
Each rule closed a code-review finding with a triggering path (one 3 MiB id evicting the 2 MB replay ring; a bare bearer echoed in an error reaching `OutputEvent::Error`; peer data in `{:?}` prints; a usage field rename losing the turn end). The surrogate keeps both the size bound and the linking of one call's events. QA: full regression green; mutations on the 4 MiB cap and the 128-byte bound were caught.

## Consequences / invariants
- U2's link: key the refused set with `bounded_id`; pass the issued bearer to `Mapper::with_secrets`; route load history through the no-turn-observation door and call `finish_replay` at the load response; use `MalformedResponse` ids to fail single requests.
- U5's frontend: tool output replaces, it does not append.
- Every new `acp/` type keeps decision 1; the per-type `debug_hides_*` tests guard it.
- `sha2` stays a dependency of the agent crate when the codex path goes (U7).
