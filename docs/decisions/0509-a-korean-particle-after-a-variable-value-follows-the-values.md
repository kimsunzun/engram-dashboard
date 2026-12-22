# ADR-0509: A Korean particle after a variable value follows the value's last character, with the pair form as fallback, from an in-repo helper

- Status: Accepted (2026-12-13, basis: user decision 2026-12-09, S37 Q7 — the particle after a name follows its last syllable (the user's wording for this part is not quoted in the sources — unverified premise) + research `docs/research/pc-link-followups-conventions-2026-12-10.md` §4.2 and §4.3 + S37 PC-link follow-ups TRD §4-7, §7 D7 and M11 (main)) · partly replaced by ADR-0511 (Frontend placement)
- Related: ADR-0372 · ADR-0373 (en.ts and ko.ts change together) · `docs/research/pc-link-followups-conventions-2026-12-10.md` (§4) · `docs/process/S37-multi-daemon/trd-pc-link-followups.md` (§2 · §4-7 · §7 D7 · M11 · U3) · `docs/process/S37-multi-daemon/prd-pc-link-followups.md` (R11 · §6) · `docs/process/S37-multi-daemon/trd-pc-link-ui.md` (§7 Q7) · Amended by ADR-0511 (Frontend placement)

## Context
Korean UI text puts a particle right after a substituted value, mostly a PC name (`「{name}」를`, `「{name}」로` in `ko.ts`; `PC {}를`, `{}은(는)`, `name@{old}(으)로` in the daemon's `approvals/text.rs` — read). The correct particle depends on the value's last sound, which the fixed text cannot know. The value is user-typed (a PC name), so it may end in Hangul, a digit, a Latin letter or a symbol. The app has no Hangul library today (`package.json`: i18next is the only i18n dependency — research §4.1).

## Decision
1. **Last-character rule** (research §4.2). Drop trailing closing marks (」 ” ’ ) ]), take the last character, then:
   - a complete Hangul syllable (U+AC00 – U+D7A3): final = (code − 0xAC00) mod 28; no final → the vowel form (를, 가, 는, 로), a final → the consonant form (을, 이, 은, 으로); for 으로/로 a ㄹ final takes 로;
   - a digit: by its Korean reading — finals on 0, 1, 3, 6, 7, 8; ㄹ on 1, 7, 8 for 으로/로;
   - anything else (Latin letters, symbols, emoji): the pair form 을(를), 이(가), 은(는), (으)로.
2. **In-repo helper, no dependency.** Rust: `ko::particle` in `crates/engram-dashboard-base` (pure, Hangul and digits only), used by the daemon's `approvals/text.rs`. Frontend: a TS twin in `src/i18n/`, tested against the same cases (one rule table).
3. **Frontend placement** (TRD M11): in Korean only, `t()` interpolation rewrites a particle attached to a substituted value (only closing marks between) and followed by a space, punctuation or the end, so `ko.ts` text stays as written. A test lists every ko key where the rewrite fires, so a new site is reviewed.

## Rejected alternatives
- **es-hangul (toss, 2.4.0, MIT)** — treats a digit as having no final ("3를" for 3, which the Korean reading 삼 makes 3을), has no pair-form fallback, reads a trailing quote or bracket as the last character, and adds a whole library (148 KB unpacked) for four particle pairs (research §4.1, read in its source and specs). Grounds: code.
- **josa (kimdhoe, 3.0.1, MIT)** — its README marks it "low-maintenance" and recommends es-hangul, and it pulls the `jongseong` dependency; it reads Latin letters by pronunciation (research §4.1, README). Grounds: research (single source).
- **Latin letters read by pronunciation** (josa; es-hangul for all-caps words) — needs a pronunciation table and breaks on user-typed names such as "Mac" or "PC-3a9f"; no table is right for every name (research §4.2). weak (no measurement).
- **Rewriting the `ko.ts` strings with explicit particle placeholders** — the rewrite in `t()` keeps `ko.ts` as written; Korean copy is left as is and redone later in one batch (S37 Q7). weak (main default M11).

## Rationale
- Research 2026-12-10 §4.2 (rule) and §4.3 (helper): only four pairs are needed; es-hangul gets digits wrong and has no fallback; josa is in maintenance mode with an extra dependency; a library adds a package for four rules (CLAUDE.md: adding packages is reported to the user).
- No library read implements a pair-form fallback; the fallback is common practice in Korean UI text, but no spec or style guide for it was found (research §4.1 — unverified as a convention).

## Consequences / invariants
- A value ending in a Latin letter or a symbol always gets the pair form (PRD §6, accepted).
- The attached-particle rewrite could fire on a copula or a word that starts with a particle syllable right after a value; the listing test of ko keys where it fires is the guard (TRD risk).
- The Rust helper and the TS twin must stay one rule: the same case table tests both.
- No Hangul package is added for this rule.
