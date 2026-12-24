# What large repositories call their docs folders

- **Status:** used for the folder names in ADR-0545 · light, main session only, no cross-family review
- **Date:** 2026-12-25 · folder listings read through the GitHub contents API on that day
- **Question:** do `reference/`, `handbook/`, `process/`, `research/` and `decisions/` say what is in them?
- **Earlier:** `human-docs-folder-naming-2026-12-24.md` (the human side only)

## Findings

| Holds | Names in use | Ours |
|---|---|---|
| Rules to follow | `docs/coding-guidelines/` (dotnet/runtime) · `styleguide/` (chromium/chromium) · repositories google/styleguide and microsoft/api-guidelines · `docs/.conventions/` (zed-industries/zed) · `docs/rules/` (flutter/flutter, contents not opened) | were in `reference/` → `conventions/` |
| How work is done | `docs/workflow/` (dotnet/runtime) · `doc/contributing/` (nodejs/node) · `docs/contributing/` (flutter/flutter) · `contributors/guide/` (kubernetes/community) | `handbook/` → `workflow/` |
| Lookup of what exists | `docs/reference/` of kubernetes/website (API, kubectl, config); Diátaxis: "Reference guides are technical descriptions of the machinery and how to operate it" | `reference/` keeps the structure documents only |
| Decisions | `docs/decisions/` (adr/madr) · `docs/architecture-decisions/` (backstage/backstage) · `docs/adrs/` (cloudfoundry/docs-book-cloudfoundry) | `decisions/` fits |
| Research | `docs/research/` (cloudfoundry/docs-book-cloudfoundry, EmpiricaAI/empirica) · `docs/investigations/` (warpfront/hipfire) | `research/` fits |
| Designs of one feature | `doc/specs/` (microsoft/terminal) · `docs/design/` (dotnet/runtime) · `product-specs/` · `design-docs/` · `exec-plans/` (OpenAI's harness engineering post) | `process/` reads as a procedure; `specs/` would fit. Open |

"Handbook": the best-known one, GitLab's, documents the guidelines and processes of a whole company (https://handbook.gitlab.com/handbook/about/). None of the repositories listed here has a `handbook/` folder. Ours came from the survey of 2026-06-24, which cited GitLab's.

## Not checked
- How common each name is overall; these are chosen examples, not a count.
- `conventions` as a plain folder name in another large repository; it was kept because the files here are already named `*-conventions.md`.
