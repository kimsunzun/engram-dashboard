# Priming growth and an editable built-in default — survey and recommendation

| Item | Value |
|---|---|
| Status | medium — 2 collectors, main grounding, codex cross-family review (high, level 2: FIX, applied below) · 2026-12-05 · feeds S25 PRD OD2 / OD11 and T-118 |
| Question | (1) As Engram gains features the always-loaded priming grows and every agent pays for it; splitting looks complex — how do peers keep it small? (2) Users want to edit or drop the built-in default without it going stale on app updates — how do peers ship editable defaults? |
| Method | Branch 1 (always-loaded budgets, progressive disclosure) and branch 2 (editable defaults vs staleness), one Sonnet collector each, official docs; main re-checked the load-bearing quotes in raw pages and the Engram code |
| Confidence legend | 확실 = grounded + independently corroborated · 가능성 높음 = grounded, single source · 불확실 = not grounded |

## Engram facts (code, 2026-12-05)

- The built-in preset `engram/default` = `engram/priming` (instruction, 27 lines / 1,572 bytes) + `engram/settings/default` (claude env `DISABLE_AUTOUPDATER`, `allowedMcpServers: engram`). Files: `builtin/presets/default.yaml`, `builtin/instructions/priming.md`, `builtin/settings/default.yaml`.
- The priming already has an index shape: it lists `engram help mail|agent|window|settings|library` for detail, then carries the mail protocol inline.
- Delivery: claude = `--append-system-prompt-file` (`backend/claude/launch.rs`); codex terminal = `-c developer_instructions='…'` built from the merged instructions file (`backend/codex/launch.rs`, `cmdline.rs`), so it shares the Windows cmd budget with the preset `-c` lines (T-87); codex app-server = `developerInstructions` (on resume only for a known codex ≥ 0.155.0 — `backend/codex/transport.rs`).
- Codex terminal mode does not carry preset instructions and skills beyond the shipped priming (`codex-terminal-omitted` notice; `backend/codex/settings.rs`).
- `engram/default` references `engram/priming` and `engram/settings/default` by path, so a copy of the preset keeps following the shipped components (`builtin/presets/default.yaml`; copy test in `asset-library/src/ops.rs`).
- `engram help` needs credentials and a reachable daemon (`daemon/src/control/help.rs`).
- A missing built-in does not block a launch (`builtin-unavailable` notice — `agent/src/commands.rs`).

## Findings

### F1. Skill and tool systems keep a small always-loaded index and loads the body on demand, with a cap on the index — 확실
- Claude Code skills: "skill descriptions are loaded into context so Claude knows what's available, but full skill content only loads when invoked"; each entry truncated at 1,536 characters; the listing budget "scales at 1% of the model's context window" (https://code.claude.com/docs/en/skills).
- Codex skills: "start with each skill's name and description, then load the full SKILL.md instructions when they decide to use that skill … this list uses at most 2% of the model's context window, or 8,000 characters when the context window is unknown" (https://developers.openai.com/codex/skills — main re-checked the 2% sentence in the raw page).
- Anthropic: "Progressive disclosure is the core design principle that makes Agent Skills flexible and scalable" (https://www.anthropic.com/engineering/equipping-agents-for-the-real-world-with-agent-skills).
- Claude Code MCP: "Only tool names and server instructions load at session start"; server instructions capped at 4,096 characters; "put critical details near the start" (https://code.claude.com/docs/en/mcp).
- Cursor rules: Always Apply vs Apply Intelligently (by description) vs file pattern vs manual (https://cursor.com/docs/context/rules — the reviewer found this URL now redirecting to Grok Build docs).
- Not universal: GitHub Copilot sends repository-wide instruction bodies with each applicable request (https://docs.github.com/en/copilot/concepts/prompting/response-customization — reviewer-sourced, not re-checked by main).

### F2. Splitting a file with imports saves nothing; only lazy loading saves — 가능성 높음
- Claude Code: "Imports help you organize a long file but don't reduce its context cost, because imported files load together with the CLAUDE.md that imports them" (https://code.claude.com/docs/en/memory). Savings come from path-scoped rules, skills, tool search.

### F3. The documented failure of on-demand loading is a weak or truncated index entry — 가능성 높음
- Claude Code drops descriptions when the listing overflows, "which removes the keywords Claude needs to match your request" (skills page); Cursor FAQ: an "Apply Intelligently" rule needs a description; Anthropic best practices: keep references one level deep, "Missed connections … links might need to be more explicit or prominent". Reviewer-sourced benchmark (not re-checked by main): runs invoking no skill rose from 12.0% with only the relevant skills to 38.5% with 202 skills available (https://arxiv.org/html/2605.24050v1, Table 2) — selection degrades as the index grows.

### F4. Products that avoid stale defaults keep the shipped default outside the user's file and combine at read time — 확실
- Claude Code: `--append-system-prompt` "Append custom text to the end of the default system prompt" vs `--system-prompt` "Replace the entire system prompt with custom text" (https://code.claude.com/docs/en/cli-reference — re-checked raw).
- Codex: `developer_instructions` "Additional developer instructions injected into the session" vs `model_instructions_file` "Replacement for built-in instructions instead of AGENTS.md" (https://developers.openai.com/codex/config-reference — re-checked raw).
- VS Code: later scopes override earlier; "The easiest way to reset VS Code back to the default settings is to clear your user settings.json file" (https://code.visualstudio.com/docs/configure/settings).
- Claude Code output styles: custom styles drop the built-in coding section "unless keep-coding-instructions is set to true" (https://code.claude.com/docs/en/output-styles).

### F5. Copy-once defaults go stale or prompt — 가능성 높음
- git init: rerun "will not overwrite things that are already there" (https://git-scm.com/docs/git-init); CRA eject "is a one-way operation" (https://create-react-app.dev/docs/available-scripts/); Debian conffiles preserve local changes and ask on conflicting upgrades (https://www.debian.org/doc/debian-policy/ch-files.html).

### F6. Opting out of a built-in is a separate explicit switch, and whoever replaces the whole default owns its staleness — 가능성 높음
- Claude `--system-prompt`, Codex `model_instructions_file`, Obsidian core-plugin toggle ("Some core plugins are disabled by default" — https://obsidian.md/help/plugins).

## Implications for Engram (main's inference — one confidence step lower)

1. **Priming = index plus the rules that must hold unasked, with a hard size budget.** Keep: who the agent is (one team, Engram connects it), the topic index with trigger words (`engram help <topic>`), and the request-reply contract in full (answer a `type=request` mail with `eg_send` carrying `reply_to` before ending the turn) — acting on a request must not depend on a help call that needs the daemon. New features add one index line, not a section. Add a size gate (test); the codex terminal cmd budget is the binding limit.
2. **Any shrink of the priming is checked with two real agents** (request → reply round trip) — ADR-0211 shortened it before without that check.
3. **Do not split the built-in into several always-attached files** — they load together; no saving (F2).
4. **The built-in stays app-owned and read-only**, updated every release.
5. **User freedom by layering:** (a) copy `engram/default` and add or remove items — the copy keeps referencing the shipped `engram/priming`, so it stays current; only a user who also replaces the priming file owns its staleness (F4, F6); (b) one setting "preset attached to new agents" = `engram/default` (default) · a user preset · none; (c) detach per agent; (d) the `engram` mount shown by default, hideable. Caveat: codex terminal agents do not carry user-preset instructions — only the shipped priming reaches them.
6. **Optional later:** a non-blocking "built-in priming changed since your copy" hint for users who replaced the priming file (derived from F5; no product source for the UI).

## Review results (codex, high, level 2 — FIX)
- Applied: user-preset layer does not reach codex terminal (must, refuted with code); copy semantics — a copied preset keeps following the shipped components (must, refuted with code); keep the reply contract inline because `engram help` needs the daemon (must, refuted with code); no live check of a thinner priming (must, not-found → implication 2); F1 narrowed (Copilot counter-example); F3 benchmark added; delivery facts corrected (`PRIMING_VALUE` is a test fixture).
- Not added (minority, no change to the recommendation): further precedents — Pi append/replace files, Gemini CLI prompt export-and-replace, systemd drop-ins vs full copies (https://github.com/earendil-works/pi/blob/main/packages/coding-agent/docs/configuration.md · https://geminicli.com/docs/cli/system-prompt/ · https://www.freedesktop.org/software/systemd/man/latest/systemd.unit) — they fit F4–F6.

## Rejected alternatives
- Copy the built-in into the user library on first start and attach the copy — goes stale on updates (F5).
- Let users edit the built-in in place — updates would overwrite edits or stop updating.
- Split the priming into several always-attached files — no context saving (F2), more parts.

## Gaps
- No primary data on how often agents fail to load on-demand detail.
- Codex AGENTS.md truncation warning, Cline / Roo / Windsurf details not read.
