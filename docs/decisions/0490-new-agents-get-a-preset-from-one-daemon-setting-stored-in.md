# ADR-0490: New agents get a preset from one daemon setting stored in the profile registry

- Status: Proposed (2026-12-10, basis: TRD review passed at `53398e92` (full, lead Claude + cross-family codex, 6 rounds); holds 12, 15 and 20 of TRD 2-4 wait for the user, so the ADR stays Proposed)
- Related: TRD `docs/process/S25-preset-library/trd.md` 11a (4) · 2-4 holds 12 · 15 · 20 · PRD R44 · OD2 · SD5 · ADR-0348 (one creation body) · ADR-0398 (no migration)

## Context
PRD R44 gives new agents a preset chosen in the Settings tab ("Preset attached to new agents"). The creation paths are several: bus `agent.new` (`verb_new`), the one creation body `create_and_start` (bus `agent.spawn --cwd`, and the WS `SpawnByCwd` that shell `agent.spawnInto` and `slot.createAgentHere` send), and the WS `CreateProfile` that the agent tree's create menu sends (`connection_core.rs` builds `AgentProfile::new`, whose `default_preset` is `true` today). The value must also take part in the library's reference rules: rename, move, relink, delete. This is the TRD 11a (4) design, written during the 2026-12-10 review (6 rounds).

Three points rest on §2-4 "Waiting for the user" holds and are recorded with the TRD default: hold 12 (where the value is stored), hold 15 (a user preset chosen there), hold 20 (explicit list versus the setting). That is why the status is Proposed.

## Decision
1. **One daemon value** with a bus read and write that the Settings tab and the LLM share. Its states are a preset path (`built-in/default` by default, or a user preset), an explicit **None**, and **not set**.
2. **Home: a registry-level field of the profile registry file** (`agent-profiles.json`, agent `persistence` `PROFILES_FILE`). The `ProfileRegistry` input that the library side already takes (`refs.rs` `referrers_of` and `reference_count`, and the profile-edit port) carries it, so no port argument is added. The `ProfileStore` **widens**: `load` and `save` carry the registry-level value, written in the same atomic file write as the profiles (today `save(&[AgentProfile])`, `load() -> Vec<AgentProfile>`, and `FileProfileStore` writes only `ProfilesFile { schema_version, profiles }`).
3. **Three states are encoded distinctly**: a preset path is a string, None is an explicit JSON `null`, not set is a missing field. Only a missing field reads as `built-in/default`. The file was never in a `v*` tag, so there is no migration (ADR-0398). A round-trip test saves and loads all three, and a test edits and saves any profile and checks the value is kept.
4. **Applied by the daemon before registration on every creation path**: `agent.new`, `create_and_start` (bus `agent.spawn --cwd` and WS `SpawnByCwd`), and WS `CreateProfile`. `agent.duplicate` is not a creation path for it; it copies the original's attachments (R53).
5. **An explicit preset list at creation replaces the setting's preset** (hold 20). `agent.new` already takes `presets`; `agent.spawn` gains an optional `presets` list carried through `create_and_start` and checked by the same partial-application validation as `agent.new`. Omitted means the setting's preset, an empty list means nothing attached, a populated list means exactly those. It is refused with `INVALID_ARGUMENT` when given with `target` (a wake). `AgentSpawnOk` gains, for a create with `presets`, the accepted attachments and the structured skips in the shape of `agent.new`'s `skipped` (`judge_new_presets`).
6. **The value is a reference.** Rename, move, relink and `library.renameMount` rewrite it through the profile-edit port like an agent attachment, and `refs.rs` counts it. It is in the delete plan itself: `ops.rs` `Referrers` and the `plan_digest` carry it with its observed value, and the confirmed delete revalidates it like any referrer, so a changed value changes the digest and refuses as a stale plan. The confirmation lists it as "Preset attached to new agents". On a confirmed detach (`detachRefs`) it is reset to `built-in/default` only if it still points to the deleted target, and the referrer line says so ("Preset attached to new agents — resets to Default (built-in)").
7. A user preset chosen here is attached as an ordinary 「프리셋」 row, and the profile's `default` flag stays false (hold 15). A preset that vanished anyway is attached as a missing path, and the launch skips it with `missing-item-skipped`.
8. The agent catalog goes 9 to 10 in the first 11a commit that changes a declaration; later commits keep 10.

## Rejected alternatives
- **A shell setting the screen passes at creation (hold 12 default stays a daemon value)** — CLI and LLM creation would stay on the built-in default, and PRD R44 covers every creation path. Grounds: `code` (the creation paths above are daemon paths that do not see a shell setting). Not rejected directly by the user; hold 12 is open.
- **A new port argument or a separate store for the value** — the library side already receives the `ProfileRegistry` input in `refs.rs` and the profile-edit port, so a registry-level field reaches them with no new argument (review round 2). Grounds: `code`.
- **Reading a missing field and an explicit None the same way** — a missing field must mean the default (the file predates the field), so None needs its own encoding, JSON `null` (review round 4). Grounds: `review`.
- **The explicit list adding to the setting's preset (hold 20 default: replace)** — an LLM asking for exact presets should get exactly those, and `built-in/default` comes along only when listed. Grounds: weak (narrative, no measurement or code fact). Not shown to the user as an option yet; hold 20 is the place it is raised.
- **Setting the profile's `default` flag when a user preset is chosen, or attaching `built-in/default` beside it (hold 15 default: neither)** — the TRD gives no reason beyond keeping the profile shape (`agent_edit.rs` `{"default": …, "presets": […]}`), and the user can attach the built-in by hand. Grounds: weak. Raised through hold 15.
- **Treating `agent.duplicate` as a creation path for the setting** — it copies the original's attachments (R53). Grounds: `code` (R53 behaviour).

## Rationale
- One value in one file means the screen, the bus and the CLI see the same setting, and the library's reference machinery needs no new input type.
- Counting it as a referrer, inside the plan digest, keeps the delete flow honest: a preset that new agents would attach cannot be deleted by a plan made before the value changed.
- The three-state encoding keeps the legacy-free file simple and makes "None" a real choice instead of an accident of a missing key.
- The explicit list on `agent.spawn` gives the LLM the same reach `agent.new` already has (LLM-first control).
- Review: TRD review passed 2026-12-10, full, lead Claude plus cross-family codex, 6 rounds, at `53398e92`.

## Consequences / invariants
- Holds 12, 15 and 20 are open. If the user answers differently, this ADR is amended or superseded; the code for them follows the TRD default until then.
- Every creation path calls the same apply step; a new creation path must call it too.
- The `ProfileStore` trait change touches every implementor and test double; saving any profile keeps the registry-level value.
- A change to the stored value must change the `plan_digest` of a delete plan that lists it.
- The bus read and write, `agent.spawn`'s `presets` and the `AgentSpawnOk` fields each need an `engram help` line and regenerated bindings and schema.
