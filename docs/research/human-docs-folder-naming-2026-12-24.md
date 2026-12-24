# Folder name for human-facing docs

- **Status:** decided — `docs/human/` (user go-ahead 2026-12-24; the ADR is linked in `docs/human`'s row of `docs/README.md`)
- **Date:** 2026-12-24 · light, one collector; the main session re-opened the empirica, halo and wolfcastle folders
- **Question:** what do repositories that separate human docs from agent docs call the human side?

Evidence rule: only sources opened in this run. "unverified" marks memory or inference. Stars / last push were read from the GitHub API during this run.

## Method and limits
- GitHub code search (`gh search code`, and `gh api search/code q='the path:<p>'`), directory listings via the GitHub contents API, a few WebFetch reads, 1 web search.
- The path counts are **file hits in the legacy code index** (files containing "the" whose path matches), **not repo counts**. They include unrelated uses and are capped/sampled. Treat them as order-of-magnitude only.
- Only the first ~30 hits per query were inspected. Absence = hypothesis.

## Q1. Physical human/agent separation

| Path queried | file hits | What the first page showed |
|---|---|---|
| docs/human | 1062 | ~8 repos, at least one false positive (hemberg-lab: biology data) |
| docs/humans | 357 | ~9 repos, 2 false positives (personal notes) |
| docs/for-humans | 199 | 7 repos, all audience folders |
| for-humans (any level) | 207 | mostly one repo (writing-skills) |
| human-docs | 324 | first page entirely whitecircle/halo |
| human-guide (as a path) | 1 | a web page folder, not docs |
| docs/ai | 68352 | **mostly docs about AI features**, so not a clean signal |
| agent_docs | 7008 | agent-facing folders (quay, paralect, razorpay, ...) |

Human-side folders found:
| Repo | Human side | Agent side | Stars / last push |
|---|---|---|---|
| https://github.com/whitecircle/halo | `human-docs/` | `agent-docs/` | 2763 / 2026-12-24 |
| https://github.com/EmpiricaAI/empirica | `docs/human/{end-users,developers}` | `docs/architecture/` ("For AI context loading") | 259 / 2026-12-23 |
| https://github.com/dorkusprime/wolfcastle | `docs/humans/` | `docs/agents/` | 3 / 2026-04-17 (weak) |
| https://github.com/jackgeek/climon2 | `docs/for-humans/` | `docs/agents/` | 0 / 2026-12-24 (weak) |
| https://github.com/projectcitybuild/pcb-web | `docs/humans/{concepts,deployment}` | none under docs/ | 6 / 2026-12-24 (weak) |
| https://github.com/roomscript/coderoom , https://github.com/rberkkaratas/tbl-vision | `docs/for-humans/` | not checked (coderoom), for-agents not checked | 8 / 0 stars (weak) |
| https://github.com/hackerspace-ntnu/SpaceGame | `docs/Human/` | not checked | 3 (weak) |

Which side gets the marked name:
- **Agent side only marked** is the dominant convention in larger projects: `AGENTS.md` next to `README.md`; GitLab `.ai/` for agent instructions with `doc/` unmarked (https://github.com/gitlabhq/gitlabhq/tree/master/.ai); `agent_docs/` in https://github.com/quay/quay-operator (147 stars), https://github.com/paralect/ship (437), https://github.com/razorpay/i18nify (28). (Larger-project generalisation = interpretation from these samples.)
- **Both sides marked** happens where both trees live side by side: halo, wolfcastle, empirica (human side), climon2.
- **Only human side marked**: pcb-web (`docs/humans/`) is the one seen.
- No ranking of human/ vs humans/ vs for-humans/ by popularity is supportable; the only popular example is `human-docs/` (halo), and it calls its own content "Halo user guide" (https://github.com/whitecircle/halo/blob/main/human-docs/README.md).
- halo's split is close to ours in labelling but not in role: its agent-docs is "the detailed reference written for the AI agents that maintain the repo", and human docs link into it.

## Q2. Official guidance
- https://agents.md/ : "README.md files are for humans: quick starts, project descriptions, and contribution guidelines." / "Think of AGENTS.md as a README for agents". Audience words: **humans** / **agents**. No folder guidance for human docs.
- https://llmstxt.org/ : "web pages are built for people"; `llms.txt` markdown is "human and LLM readable". No human-folder naming.
- https://code.claude.com/docs/en/memory : CLAUDE.md = "instructions you write to give Claude persistent context". No human-folder naming seen in the part read.
- https://docs.github.com/en/copilot/how-tos/configure-custom-instructions/add-repository-instructions : "Agent instructions are used by AI agents." Names only the agent side.
- https://learn.chatgpt.com/docs/agent-configuration/agents-md (redirect from OpenAI Codex docs): agent files only.
- https://openai.com/index/harness-engineering/ : `docs/` is the agent-readable system of record (design-docs/, exec-plans/, product-specs/, references/); no human-only folder seen. (Read through a summarizing fetch.)
- Cursor: cursor.com/docs/context/rules returned a 308 to an unrelated domain (docs.grok.com). Not followed. **Unverified.**
- https://diataxis.fr/explanation/ : explanation may also be called "Discussion", "Background", "Conceptual guides", "Topics". Splits by user need, not human vs agent.
- https://docs.gitlab.com/development/documentation/site_architecture/folder_structure/ : "separated by top-level audience folders": `doc/user`, `doc/development` (for contributors), `doc/administration`.
- Kubernetes https://kubernetes.io/docs/contribute/style/page-content-types/ : types concept / task / tutorial / reference.
- **Not found**: any official standard naming a "human docs" folder (looked at the sources above plus one web search).

## Q3. Is "name the folder after the reader" established?
Yes, for reader *roles* (not for "human").
- GitLab: `doc/user/`, `doc/development/` (URL above).
- Django: `docs/internals/`, "Documentation for people hacking on Django itself" (https://github.com/django/django/blob/main/docs/internals/index.txt).
- CPython: `InternalDocs/`, "intended for CPython maintainers" (https://github.com/python/cpython/blob/main/InternalDocs/README.md).
- Kubernetes community: `contributors/` (https://github.com/kubernetes/community/tree/master/contributors).
- Microsoft Terminal: `doc/user-docs/` (https://github.com/microsoft/terminal/tree/main/doc).

## Q4. Overview / explanatory folder names; what "guide" means
- Vite `docs/guide/`: the main end-user guide (getting started, features, philosophy, why) (https://github.com/vitejs/vite/tree/main/docs/guide). 85k stars.
- halo `human-docs/` self-describes as "user guide".
- climon2 `docs/for-humans/guide/`: "How to install, use and configure".
- Kubernetes website `content/en/docs/concepts/` (incl. `overview/`, `architecture/`) (https://github.com/kubernetes/website/tree/main/content/en/docs/concepts).
- Django `docs/topics/`, `docs/intro/`, `docs/howto/`, `docs/ref/` (https://github.com/django/django/tree/main/docs).
- rustc `rustc-dev-guide`: a guide for compiler developers (https://github.com/rust-lang/rustc-dev-guide/tree/master/src).

Reading (interpretation, confidence: likely): "guide" usually means a task/learning manual for **users or contributors** of the software. So the owner's confusion is reasonable on two counts: (a) it does not say human vs AI, and (b) it suggests how-to text, not picture-first system explanation. "guide" still implies a human reader by convention in ordinary repos, but that signal weakens in a repo where agents read nearly everything under docs/.

## Q5. Candidates
| Candidate | Precedent | Against |
|---|---|---|
| docs/human/ | empirica `docs/human/`; SpaceGame `docs/Human/` | small-repo evidence; "human" alone reads slightly odd as a noun; empirica uses it for text docs that agents may still read (unverified) |
| docs/humans/ | wolfcastle, pcb-web, 0x00-Community/acdev | weak (under 10 stars each); plural vs singular has no convention; can read as "docs about people" |
| docs/human-guide/ | only `docs/human-guide.md` as a **file** (https://github.com/logesh45/better-source-control, 1 star); as a folder: not found beyond one web-page dir | keeps the word "guide", which implies how-to; near no folder precedent |
| docs/for-humans/ | climon2, coderoom, tbl-vision, Memodi | weak repos; prefix is wordier; but it states the reader unambiguously and climon2 defines exactly this meaning |
| docs/guide/ | vite and many (very strong) | says nothing about human vs AI; suggests usage manual; owner already confused |
| docs/overview/ | Kubernetes `concepts/overview/`; `overview.md` files | names content, not reader; agents would plausibly treat an "overview" as a source of facts, contrary to your rule (interpretation) |

**Ranking (not the final pick):**
1. `docs/for-humans/`: states the reader with no ambiguity, and also signals to agents "not your input". Precedent exists, but only in small repos.
2. `docs/human/` (or `humans/`): short, pairs with the owner's wording; `human/` has the one mid-size precedent (empirica, 259 stars).
3. `human-docs/`: the single popular precedent (halo, 2.7k), but halo places it at the root as a sibling of `agent-docs/`; inside docs/ it would read `docs/human-docs/` (redundant). If a root-level folder is acceptable, this moves to 1st.
4. `docs/human-guide/`: matches the owner's phrase, thinnest precedent.
5. `docs/guide/`: strongest general precedent but fails the stated purpose.
6. `docs/overview/`: fails the audience purpose.

Note (interpretation): the name alone does not stop agents from reading it; a one-line rule in the agent instructions file and in the folder README is what enforces "write-only for agents". halo and climon2 both state the audience in a README.

## Q6. Dated research notes as a permanent group
- Yes. https://github.com/warpfront/hipfire `docs/investigations/<date>-<topic>/` (888 stars, pushed 2026-12-24). Its README: "Records under this directory are preserved historical discovery: research threads, falsification logs, and dated field notes. They are not the live product surface." and "Preserve every existing record body byte-for-byte; never rewrite or delete historical prose." It routes present-tense facts to an index (`../INDEX.md`).
- https://github.com/cloudfoundry/docs-book-cloudfoundry `docs/research/<topic>/README.md`: "Research describes what was found and makes no choice. The choice is made in an RFC or an ADR."
- https://github.com/anthropics/buffa `docs/investigations/` (982 stars): per-topic files/folders; no README index seen in the listing portion read (absence unconfirmed).
- https://github.com/rekal-dev/rekal-cli `docs/research/README.md`: index table (doc / question it answers); here docs are revised and the paper wins on conflict, so not append-only.
- Proposal-type cousins keep permanent groups: `rfcs/` (https://github.com/tensorflow/community/tree/master/rfcs, "stores approved RFCs"), `keps/` (https://github.com/kubernetes/enhancements), `design/` (https://github.com/golang/proposal).
- `archive/` exists too (empirica `docs/archive`), meaning retired material; this run did not read its definition.

Implication for the owner's question (interpretation): research notes are commonly treated as a dated, preserved record: kept, indexed, superseded rather than edited, and explicitly not a source of current truth.

## Not verified
- Repo-level counts per folder name (only file hits and sampled first pages).
- Cursor official docs; Anthropic guidance on human-facing folder names (not found in the one page read).
- Whether agents in the listed repos actually avoid the human folders.
- Stars and last push for BimBim134, burvy, Memodi, higor-prado were not read.
