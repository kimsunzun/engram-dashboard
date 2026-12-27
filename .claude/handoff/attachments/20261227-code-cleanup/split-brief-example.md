You are a subagent — this brief is canonical. You act as the coder of a pure move: one large file is split into files by subject. Behaviour stays exactly the same.

Working folder: I:/Engram/apps/engram-dashboard-wt3, branch v0.5.0/refactor/split-agent-commands. Start EVERY shell command with cd to it. The untracked docs/process/S52-agent-harness-plugins/structure.html is not yours. Never edit or build in the other engram-dashboard folders.

# File: crates/engram-dashboard-agent/src/commands.rs
Must read: ~/.claude/references/worker-rules.md, .claude/worker-rules.md, ~/.claude/skills/engram-code-conventions/references/conventions.md, .claude/skill-bindings/code-conventions.md, .claude/skill-bindings/implement.md "Coder checks before hand-over" with what it names, docs/process/S82-split-large-files/README.md, and the plan C:/Users/kimsunzun/AppData/Local/Temp/claude/s/186394246258/scratchpad/survey/G.md: "Rules for all five", "Gates and lists that name these files" and section G2. The plan was made at an older commit (S74, S76, S77, S80 landed since; docs/reference is gone): list the items again and correct the plan where the code moved on. Group by subject; if an item sits better elsewhere than the plan says, put it there and say so.

# How
- Do the moves with a script or careful cuts, not by retyping: every moved item keeps its text, comments and order. Only use lines, visibility (pub(super) where a sibling needs it, pub(crate) only where another module already uses it), super:: paths, include_str! paths and what cargo fmt does may differ.
- The parent keeps its path, its header (shortened only where a sentence now belongs to a moved part and moves with it) and every public path through re-exports. No caller outside the file changes, unless a test reads the source file by path.
- Inline tests leave the parent: to <module>/tests.rs or beside the item they test; same test names. If the module path of a test changes, list old and new names.
- Each new file starts with a short head comment only if it has a responsibility boundary the names do not show.
- Tests and gates that read source text (include_str!, split markers, ci.yml path lists, scripts/harness-word-gate.txt) must go on guarding the same code: a scan that silently finds nothing any more is a defect. List each one and how it was re-pointed; for each source scan prove by a planted violation that it still bites.
- Order the work so that the build is green after each file.
- No renames, no rewording, no clean-ups, no dead-code removal. Found something wrong: report it.
- Patterns to follow: git show 88d2222b0 (asset-library lib.rs) and git show f1ed0fa68 (layout/commands.rs).
- The branch v0.5.0/fix/tracking-sweep changes about 77 lines here and is close to its merge: return a small table, which new file each of its hunks belongs to (git diff origin/master...v0.5.0/fix/tracking-sweep -- crates/engram-dashboard-agent/src/commands.rs).
- The declaration block stays whole and byte-identical: its /// lines feed bindings, help and catalog_version.
- CPU on this PC is shared with a measuring session: use --test-threads=4 and no more than one cargo command at a time.
# Proof of a pure move (return its output)
Compare the multiset of non-blank lines of the old file with that of all new files together, ignoring leading spaces, and explain every remaining difference by category (use, visibility, path, fmt re-wrap). git diff of generated bindings is empty after the test run (line endings aside; restore files that differ only in line endings).

# Forbidden
Spawning subagents, commits, staging, editing docs/decisions, docs/tracking.md, launching the app, installing tools, touching processes you did not start. Temporary files only under C:/Users/kimsunzun/AppData/Local/Temp/claude/s/186394246258/scratchpad/split2 .

# Checks before handing over
The affected set (node scripts/affected-tests.mjs) by split run and the gates block with its two allowed skips. Test counts per crate before and after (0 lost, 0 added). Known under load: 5 s timeouts in src/util (T-308), ws_e2e case09 (T-83): report, do not loop.

# Return (English, short)
Table: new file, subject, lines; the size of the parent; the move proof; the source scans; tests and gates; differences from the plan; doubts and anything found wrong.