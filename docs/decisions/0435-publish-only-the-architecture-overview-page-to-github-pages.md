# ADR-0435: Publish only the architecture overview page to GitHub Pages through an Actions workflow

- Status: Accepted (2026-12-02, basis: user request 2026-12-02 + measured raw-file content type) · partly replaced by ADR-0545 (decision 1 path docs/reference/architecture.html)
- Related: ADR-0397 (cross-platform probe — the other non-gate workflow) · ADR-0232 (ci.yml path filter) · S51 (`docs/process/S51-architecture-bilingual/`) · tracking T-158 (Node.js 20 action pins) · Amended by ADR-0545 (decision 1 path docs/reference/architecture.html)

## Context
README's "Architecture" link pointed at `docs/reference/architecture.md`, the agent-facing canonical text. The user wants that link to open the human overview page instead — 「아키텍처 모듈은 우리 html하고 연결해야될듯? 사람이 봐야되는거잖아」 — with English as the default and Korean behind a switch — 「영문이 디폴트면 될듯」 (done in S51).
GitHub does not render an `.html` file: the file view shows its source, and the raw URL serves it as `text/plain` with `X-Content-Type-Options: nosniff` (measured 2026-12-02 on `raw.githubusercontent.com/.../docs/reference/architecture.html`). A browser shows the page only from a host that serves it as HTML. The repository is public; Pages was off.

## Decision
1. Pages source = GitHub Actions. `.github/workflows/pages.yml` publishes exactly one page: `docs/reference/architecture.html` as `/architecture.html`, plus an `index.html` that forwards to it. Nothing else in the repository becomes part of the site.
2. It deploys from `master` only — on a push that changes the page or the workflow, or a manual run on `master`. A manual run on another branch builds and does not deploy.
3. README's "Architecture" link points at `https://kimsunzun.github.io/engram-dashboard/architecture.html`; `architecture.md` stays linked next to it as the canonical text for contributors.
4. Actions are pinned by commit SHA, as in `ci.yml`.

## Rejected alternatives
- Serve the whole `docs/` folder from `master` (Pages "deploy from a branch") — no workflow needed, but every ADR, research note and tracking item gets a site URL and search indexing, while readers coming from README need one page. Rejected directly by the user (「일단 A만 하던지」, choosing the one-page option).
- Keep linking the file in the repository, no Pages — the reader sees HTML source, and the raw URL is served as plain text (measured, above).

## Rationale
The user asked for the README link to open the human page (Context). Hosting a project's architecture document on GitHub Pages is common practice — rust-analyzer serves its architecture doc at `rust-analyzer.github.io/book/contributing/architecture.html`, which two of our research notes cite. Publishing one file keeps the site to what README readers need.

## Consequences / invariants
- The published copy changes only when `docs/reference/architecture.html` or the workflow changes on `master`; `architecture.md` stays canonical and the page is redrawn from it on request (`docs/README.md`).
- Repository Settings → Pages must stay on "GitHub Actions"; switching it to "deploy from a branch" stops this workflow's deploys from showing.
- The `checkout` pin is the same Node.js 20 one as `ci.yml`; T-158 bumps all workflows together.
- `pages.yml` is not a gate: `ci.yml` stays the only merge check (`docs/handbook/branch-commit.md`).
