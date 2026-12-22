# ADR-0485: The profile file is read entry by entry; an entry of an unknown backend kind is kept as read and written back unchanged

- Status: Accepted (2026-12-10, basis: user decision 2026-12-10 「무시하고 해」 on tracking T-33, choosing option 1 (tolerant read, skipped entries written back) + main decisions in TRD `docs/process/S60-tracking-quick-wins/trd.md` §3 T-33 (hierarchy, projection, refusal wording, forks F1 and F2) + PRD+TRD review PASS 2026-12-10, full, five rounds)
- Related: TRD `docs/process/S60-tracking-quick-wins/trd.md` §3 T-33 · §4 · §6 item 2 · PRD `docs/process/S60-tracking-quick-wins/prd.md` R1 · tracking T-33 · ADR-0291 (R7 shape check shared by load and save, R8 and R9 copy aside, R2 newer edition refused) · ADR-0314 (decision 5, the new profile file name) · ADR-0398 (no reader for unshipped shapes) · ADR-0072 (one-level hierarchy) · `crates/engram-dashboard-agent/src/persistence/mod.rs` · `crates/engram-dashboard-agent/src/profile.rs` (`AgentCommand`, `normalize_hierarchy`, `reparent_one_level`)

## Context
- The profile file `agent-profiles.json` is read as one list. `read_list` deserializes every entry, and one entry that fails makes the whole file fail the owner's shape check (`list_shape`, ADR-0291 R7). The file then counts as damaged: it is copied to `.corrupt` before the first save and overwritten with an empty list (ADR-0291 R8 and R9).
- `AgentCommand` is `#[serde(tag = "kind")]`. So a profile written by a build that knows one more backend kind (or by one that still knows a kind a later build removed) is unreadable to the other build, and a downgrade loses the whole roster. The trigger is real: the `Codex` kind shipped in `v0.3.2`.
- ADR-0291 R2 covers the case only when the newer build raises `schema_version`. The `AgentCommand` doc in `profile.rs` asks for that bump today. A refusing build then runs read-only for the whole run with an empty registry (ADR-0291 R17), and if the bump is forgotten the roster is lost as above (ADR-0291 「Consequences」, 「T-33 is not closed」).
- `agent-profiles.json` is in no `v*` tag yet (`v0.4.0` still writes `agents.json`, and ADR-0314 decision 5 never reads the old file). So a rule that lands before `v0.5.0` is carried by every build that ever writes this file. By ADR-0398 no reader for older shapes is designed.

## Decision
1. **The profile file is read entry by entry.** An entry is skipped only when `command.kind` is a string that is not one of this build's `AgentCommand` tags. An entry of a known kind that fails to deserialize, or with no string kind, keeps today's rule: the whole file is damaged and copied aside before the first save. The list of known tags lives next to `AgentCommand`, and a test pins it to the serde variants.
2. **Skipped entries are kept as read and written back unchanged.** The kept entries are the raw JSON values from the load the registry came from (the first load, the same rule as `Claim`), in file order. Every save writes the registry's entries, then the kept ones. Nothing edits them. A kept entry is written back equal as a JSON value; key order may differ. A load refusal (newer edition, unreadable) is unchanged and keeps nothing.
3. **Kept agents take part in every one-level hierarchy rule (ADR-0072) with their stored `(id, parent_id)`, and are never changed.** The rules are `normalize_hierarchy` (dangling, self-parent, two-level, a node that is a parent) and `reparent_one_level` (the parent must be a root, the moved node must have no children). The registry gets the kept pairs from the store at load as an extra read-only input.
   - A known child whose stored `parent_id` names a kept agent is not dangling; its link is kept on save when it is valid under ADR-0072.
   - A known node with a kept child counts as a parent, so moving it under another agent is refused.
   - A kept agent's own link is left alone even when a rule would clear it (for example when its known parent is deleted). The build that knows its kind normalizes it.
   - For known agents the existing normalization rules still win: a link that is already invalid is cleared as today. In a pre-existing chain A → H → C (H kept, C known), C's link is cleared on save and H's link stays as read.
4. **A move refused only because the moved agent's children are all kept agents says why.** The text is "This agent has child agents with backend kinds this version cannot show." The registry's reparent returns a refusal reason value instead of a `bool`, through `AgentManager::try_reparent_agent`, and both refusal routes map it to that text: the bus verb `agent.move` and the WebSocket `ReparentProfile` request. Other refusals keep their current text. It is an English-only bus/CLI error string, like the other `CommandError` texts.
5. **One registry projection presents a profile for outbound use.** A stored `parent_id` that names a kept agent becomes `None`. Every outbound route reads through the presented reads: the daemon wire profile, and the manager roster behind `agent.list` and the move-refusal read. The raw reads stay for the write-back paths, so a snapshot round trip never clears the stored link. The render invariant "no dangling parent reference" (ADR-0072) holds for every outbound view.
6. **The shape check and the read share the rule (ADR-0291 R7 D1).** A file whose only problem is unknown kinds is usable, not damaged.
7. **Skipped entries are reported by one WARN at load** naming the count and the unknown kind tags (no field values). There is no lasting signal (fork F2).
8. **A new `AgentCommand` variant needs no `schema_version` bump.** Only builds with this rule are protected; builds without it are older than the file. The `AgentCommand` doc changes in the same commit as the code.

## Rejected alternatives
- **Rely on raising `schema_version` for every new kind, so an older build refuses (ADR-0291 R2; option 2 in tracking T-33)** — it protects only when the bump is never forgotten, and a refusing build runs read-only with an empty registry for the whole run (ADR-0291 R17). Grounds: code. Rejected directly by the user (option 1 chosen 2026-12-10).
- **Keep accepting the roster loss (option 3 in tracking T-33)** — the `Codex` kind already shipped in `v0.3.2`, so one entry of a kind the build does not know takes every other agent with it on a downgrade. Grounds: code. Rejected directly by the user.
- **Skip any unreadable entry, not only an unknown `kind` (fork F1)** — the user's wording names unknown kinds only, and other damage keeps the copy-aside rule so a broken entry is set aside with the file rather than carried silently. weak (main decision, not yet shown to the user).

## Rationale
- Code at `0c3b99b4` (TRD §1): `read_list` fails the whole list on one entry; `list_shape` calls it, so load and the re-check before save agree on damage; the `AgentCommand` doc requires a `schema_version` bump today.
- The user chose option 1 of tracking T-33 on 2026-12-10 (「무시하고 해」). The hierarchy, projection and refusal rules are main decisions that keep the stored links of kept agents intact for the build that knows them, while every outbound view still satisfies ADR-0072.
- PRD+TRD review PASS 2026-12-10 (full, lead Claude plus cross-family Codex, five rounds).

## Consequences / invariants
- `agent-profiles.json` keeps `schema_version` 1. No wire or protocol shape changes.
- Kept entries cannot be shown or deleted by a build that does not know them (accepted). Id collisions are not handled (ids are UUIDs).
- Accepted limits: a new value of another enum inside a known kind (`output_format`, `restart_policy`) still fails the whole load; duplicate names can arise because an older build cannot see kept agents.
- Breaking the projection would put a dangling `parent_id` on the wire or in `agent.list`; breaking the write-back would make an older build erase entries again. Tests pin: unknown-kind round trip with no `.corrupt` copy, a known child of a kept parent shown at the root on both outbound routes, the refused move with its wording on both routes, and the A → H → C chain.
- ADR-0291's 「T-33 is not closed」 cost no longer applies to builds carrying this rule; R2 still guards a real edition change.
