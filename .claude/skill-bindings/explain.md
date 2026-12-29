# explain binding — engram-dashboard

## Storage location

- Every explanation page that belongs to a task (including pre-PRD design discussion) goes in that task's folder `docs/process/<task>/` — not in `.claude/explain/` — and is committed with its line in the folder's `README.md` (CLAUDE.md 「Development order」). If the folder does not exist yet, ask the user. `.claude/explain/` is only for one-off pages outside any task.
- Picture pages that show how the app is built now = `docs/human/` — only when the user asks, English and Korean in one file; rules = `docs/README.md` 「For people」.
- A task's PRD·TRD explanation page = `docs/process/<task>/spec-brief.html` — the explain 「Design review document」. The "brief" in the file name is not the explain 「Briefing」 type.
- For a task that shows PRD·TRD separately (implement binding 「User-facing HTML」) = `docs/process/<task>/prd.html` · `trd.html` — these are also 「Design review document」s.
- A task's final review report = `docs/process/<task>/final-report.html`
- `<task>` = the folder that holds that task's `prd.md` · `trd.md` (e.g. `S25-preset-library`).
