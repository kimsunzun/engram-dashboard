# ADR-0511: The Korean particle rule runs wherever a real value is filled in: t() interpolation and the Sentence filler

- Status: Accepted (2026-12-14, basis: main decision during S37 U3 coding — the U3 coder's count of the ko sites, read in code)
- Related: Amends ADR-0509 (Frontend placement) · ADR-0372 · ADR-0373 · `docs/process/S37-multi-daemon/trd-pc-link-followups.md` (§4-7 · U3)

## Context
ADR-0509 decision 3 put the frontend particle rewrite in `t()` interpolation only. At both ko sites where the rule fires (`pcLink.nameHint`, `pcLink.removeTitle`) the caller passes the literal `'{name}'` to `t()` and `Sentence` (`src/slots/settings/pcLink/peerUi.tsx`) fills the real name afterwards as an isolated `<bdi>` node (`PcConnectionTab.tsx` nameHint, `EditPcDialog.tsx` removeTitle — read). A rewrite in `t()` alone sees the value `{name}`, whose last character is not Hangul, so it would always print the pair form. In the daemon, two of the four sites quote the value with ASCII quotes before the particle (`이름 "…"은(는)`, `announced_text` `"…"(으)로`), so choosing from the quoted string would also always give the pair form.

## Decision
1. One shared function `applyParticles(text, values, lang)` in `src/i18n/koParticle.ts`. Both `t()` interpolation and `Sentence` call it, so the rule runs wherever a real value is filled in. `Sentence` keeps the `<bdi>` isolation of the value; only the particle text next to it changes.
2. Daemon `approvals/text.rs`: all four sites use `ko::particle`; the two ASCII-quoted sites choose from the value inside the quotes (`quote_then`).
3. ADR-0509 decisions 1 and 2, the listing test of ko keys where the rewrite fires and the shared case table stay as they are.

## Rejected alternatives
- **Pass the real name through `t()` at the two sites and drop `Sentence` there** — the names are user-typed or unauthenticated LAN-announced values; this loses the `<bdi>` isolation `Sentence` gives (`peerUi.tsx`). Grounds: code.
- **Keep the rewrite in `t()` only, as ADR-0509 decision 3 said** — both live ko strings would always show the pair form, so the rule would never take effect (read in code). Grounds: code.

## Rationale
- The U3 coder counted every `<Sentence` call site (15) and every ko key with an attached particle: only the two keys fire, and both go through `Sentence` (code).
- U3 review (Claude lead PASS; Codex, its one must withdrawn) checked that the rule runs at both places and is a no-op for English.

## Consequences / invariants
- Any new place that fills a translated template with a real value must call `applyParticles` (or go through `t()` or `Sentence`); the listing test in `koParticle.test.ts` flags a new ko key where the rewrite fires.
- A particle choice in the daemon is made from the visible bare value, never from a quoted or escaped string.
