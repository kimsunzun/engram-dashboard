# Naming survey — the "kind of agent program" (today: backend)

- **Status:** light research, no decision recorded yet. Feeds T-134 (ACP chat backends + agent plugins; topic S52).
- **Date:** 2026-12-02
- **Method:** `/engram-research` light — one collector (Sonnet) over docs, source type names and UI text of ~16 products; main grounded the two load-bearing definitions (VS Code, Warp) against the raw docs. No cross-family review (light tier).
- **Question:** what do others call "Claude Code vs Codex vs Gemini CLI", as opposed to a running instance and to the model / model provider?

## Bottom line

- No single universal term. Plain "agent" is most common for the kind (ACP registry, Zed "External Agents", JetBrains, Copilot "coding agents", Warp "CLI agents", emdash UI) — but it collides with our use of "agent" for a running instance.
- The only term defined precisely as "not the model" is **agent harness**: VS Code — "An agent harness is the software layer that runs an agent session. It turns a language model into an agent … why changing a harness is different from changing a model, an agent role, or an execution environment." (code.visualstudio.com/docs/agents/concepts/agent-harnesses.md, grounded); Warp — "A harness is the agent runtime that works on a task. Choose the Warp Agent, Claude Code, Codex, or Pi" (docs.warp.dev/factories/harnesses.md, grounded); paseo product doc prose.
- "provider" collides: agent runtime in t3code/paseo, but model vendor in Zed, VS Code, Warp.
- "backend" (our current word) is used only by AionUi among the surveyed products.

## Collector result (verbatim)

# Naming survey: "kind of agent program you can launch" (Claude Code vs Codex vs Gemini CLI)

Collected 2026-12-02. Confidence: certain = quoted from a fetched file/page; likely = inferred from several fetched hits; unknown = not found within budget.

## Key conclusions (first)
1. No single universal term. For the *kind*, the words found are: "agent" (ACP, Zed, JetBrains, Copilot, Warp UI, emdash UI), "provider" (t3code, paseo, emdash code), "harness" (VS Code, Warp, paseo product doc), "executor" (vibe-kanban), "CLI tool" (Crystal), "program" (claude-squad), "TuiAgent" (Orca), "backend" (AionUi).
2. The only term that is defined precisely as "the thing that is not the model" is **agent harness**. VS Code defines it and contrasts it with model, agent role, and execution environment. Warp uses it for Claude Code / Codex / Pi / Warp Agent.
3. "provider" collides with model-provider usage. In t3code and paseo it means the agent runtime (Codex, Claude Code). In VS Code, Zed and Warp docs, "provider" means the model vendor or the vendor relationship ("Add Model Providers and Local Models", "provider relationship"). Same word, two meanings across the ecosystem.
4. "backend" (our current word) appears as the kind word only in AionUi ("Supported backends - Claude Code, Codex, Gemini..."). It is a minority usage.

## Table
| Product | Word for agent-program kind | Word for running instance | Word for model / model provider | Source | Conf. |
|---|---|---|---|---|---|
| ACP spec + registry | "agents" ("Registry of agents implementing the Agent Client Protocol"; registry entry id "claude-acp", name "Claude Agent") | unknown ("session" is the protocol term, not re-verified here) | unknown in registry; registry author field is a vendor ("authors": Anthropic...) | github.com/agentclientprotocol/registry README + claude-acp/agent.json; agentclientprotocol.com/get-started/agents.md | certain (kind) |
| Zed | "External Agents" ("External Agents are agents that integrate with Zed through ACP"); config key `agent_servers`; Rust trait `AgentServer` (crates/agent_servers) | "thread" ("Claude Agent thread", "Codex thread") | "provider" = vendor ("their own provider relationship"; "agent provider"); model = "model selection" owned by the agent | zed.dev/docs/ai/external-agents; github.com/zed-industries/zed docs/src/ai/external-agents.md; crates/agent_servers/src/agent_servers.rs | certain |
| JetBrains AI Assistant | "agent" / "ACP-compatible agents", "Install an agent from a registry", "Add a custom agent" | unknown | unknown (docs say agents usable without a JetBrains AI subscription) | jetbrains.com/help/ai-assistant/acp.html | certain (kind) |
| emdash | type `AgentProviderId` (packages/plugins/src/agents/types.ts); UI label "Default agent" (DefaultAgentSelector.tsx), "Select agent"; some forms label "Provider" | task / "AcpTurn", unknown for instance proper | unknown (not located) | github.com/generalaction/emdash (cloned at HEAD) | certain (names), mixed usage |
| paseo | type `AgentProvider = string` (packages/protocol/src/agent-types.ts); README "Multi-provider: Claude Code, Codex, Copilot, OpenCode..."; docs/product.md "supported agent harnesses ... extend provider support through plugins" | "agent" (an `Agent` has `provider: AgentProvider`) | "model" ("Pick the right model for each job") | github.com/getpaseo/paseo README, docs/product.md | certain |
| t3code | "Provider" = "The agent runtime T3 Code controls, such as Codex or Claude Code" (docs/internals/00_glossary.md); also "driver kind"; code `ProviderAdapter` | "provider instance" ("Route by provider instance, not driver kind"); durable unit is "Thread" | "model" (README "Change models in the middle of a thread") | github.com/pingdotgg/t3code docs/internals/00_glossary.md, 03_providers.md | certain |
| vibe-kanban | Rust `BaseCodingAgent` enum, crate "executors", trait `StandardCodingAgentExecutor`, config key `executors`, `ExecutorProfileId`; prose "coding agents" | "workspace" / `ExecutionProcess` | unknown (not checked) | github.com/BloopAI/vibe-kanban crates/executors, docs/configuration-customisation/agent-configurations.mdx, docs/index.mdx | certain |
| claude-squad | "program" (flag `-p, --program`: "Program to run in new instances"; config `default_program`, profiles with `program`) | "instance" / "session" | "model" appears only inside the program args (aider --model ...) | github.com/smtg-ai/claude-squad README | certain |
| Conductor | docs nav "Agents and tools"; landing text "runs Claude Code, Codex, and Cursor in isolated workspaces" | "workspace" | unknown | docs.conductor.build (page body not retrieved) | uncertain |
| Crystal | "CLI tool" (docs/ADDING_NEW_CLI_TOOLS.md, `CliToolRegistry`, `AbstractCliManager`) | "session" / "panel" (`AbstractAIPanelManager`) | unknown | github.com/stravu/crystal | certain (kind), likely (instance) |
| Orca | type `TuiAgent` (src/shared/agent-launch/catalog/tui-agent.ts); `TUI_AGENT_CONFIG`; README "your Claude Code or Codex" | "agent session" (src/shared/agent-session) | unknown | github.com/stablyai/orca | certain |
| AionUi | "backend" (README: "supported backends include Claude Code, Codex, Hermes Agent, Gemini..."; type `AcpBackendConfig`) | unknown ("Teammate agents" for roles) | "model" ("each Teammate uses its own model through the selected backend") | github.com/iOfficeAI/AionUi README, docs/prds/conversations/custom/custom-agent.md | certain |
| OpenHands | "Agent" is the reasoning-action loop component, not a third-party CLI; it does not model "Claude Code vs Codex" as a kind in the page read | unknown (not verified) | "LLM" ("Query LLM to generate next actions") | docs.openhands.dev/sdk/arch/agent.md | likely; not a comparable concept |
| Warp | "CLI agents" ("Third-party CLI agents overview"); for orchestration "harness" ("A harness is the agent runtime that works on a task ... Warp Agent, Claude Code, Codex, or Pi") | "factory agent" / "cloud run" | "model" set separately ("Set the harness, model, and ... authentication") | docs.warp.dev/agents/cli-agents/overview.md, docs.warp.dev/factories/harnesses.md | certain |
| VS Code | **"agent harness"** ("VS Code supports multiple agent harnesses, including Copilot, Anthropic Claude, and OpenAI Codex"); page titles "Choose an Agent Harness", "Agent Harnesses" | "session" ("agent session"); "agent role" and "execution environment" are separate | "model"; "Add Model Providers and Local Models" (provider = model vendor) | code.visualstudio.com/docs/agents/concepts/agent-harnesses.md, /docs/agents/run/agent-harnesses.md | certain |
| GitHub Copilot | "third-party coding agents" / "coding agents" ("Partner agents", "Supported coding agents") | "agent session", "task" | "models" section separate (Auto model selection, Bring your own key) | docs.github.com/en/copilot/concepts/agents/about-third-party-agents | certain |
| Cursor | unknown (page fetch returned model catalog JSON, nothing usable) | unknown | unknown | cursor.com/docs/cli/overview | unknown |

## Definition quoted (strongest evidence for a precise term)
VS Code: "An agent harness is the software layer that runs an agent session. It turns a language model into an agent by connecting the model to context and tools ... why changing a harness is different from changing a model, an agent role, or an execution environment." (code.visualstudio.com/docs/agents/concepts/agent-harnesses.md)
Warp: "A harness is the agent runtime that works on a task." (docs.warp.dev/factories/harnesses.md)
t3code: "Provider: The agent runtime T3 Code controls, such as Codex or Claude Code."

## Counts for the kind word (products where it is the primary or a documented term)
- agent (plain): ACP, Zed ("External Agents"), JetBrains, emdash UI, GitHub Copilot ("coding agents"), Warp ("CLI agents"), Conductor nav = 7
- provider: t3code, paseo, emdash (type name) = 3 (all three also use it for agent runtime, not model vendor; Zed/VS Code use it for model vendor)
- harness: VS Code, Warp, paseo (product.md prose) = 3
- one each: executor (vibe-kanban), program (claude-squad), CLI tool (Crystal), TuiAgent (Orca), backend (AionUi)
Instance word: "session" (VS Code, Copilot, Crystal, Orca, claude-squad) and "thread" (Zed, t3code) dominate; "provider instance" in t3code.
Model word: "model" nearly everywhere; "LLM" in OpenHands.

## Interpretation (mine, not sourced)
Candidates for our code:
1. **agent harness** (short: "harness"), evidence: VS Code (explicit definition separating harness from model/session), Warp, paseo prose. Pros: unambiguous vs model provider, includes Claude Code, Codex, Gemini CLI. Cons: newer jargon, nontrivial for newcomers.
2. **agent** (e.g. "agent kind" / "agent type"), evidence: ACP, Zed, JetBrains, Copilot, emdash UI. Pros: the ACP/Zed/JetBrains vocabulary matches the protocol we plan to adopt. Cons: collides with running instance ("an agent" = instance in paseo/Warp/our code), so needs a suffix like "kind".
3. **provider**: three peers use it (t3code, paseo, emdash), but VS Code, Zed and Warp use it for the model vendor, and our task text also treats Anthropic/OpenAI as "model provider". Highest collision risk; not recommended by this evidence.
Lean (interpretation): "agent harness" as the concept name, or "agent kind" in identifiers if a shorter ACP-aligned word is preferred. Not a decision.

## Gaps / not verified
- ACP schema.json path returned 404, so ACP protocol-level words (agentInfo, session) were not quoted; Cursor, Conductor page body, OpenHands instance term, emdash model term, vibe-kanban model term: unknown.
- Prior project research files were only grepped (docs/research/acp-chat-backend-unification-2026-12-01.md): it uses "backend" as our own word and "agent"/"adapter" for peers; no naming conclusion there. Other listed files were included in the grep but showed no naming hits.
- t3code clone failed (Windows checkout), so t3code evidence comes from gh api raw docs only. Clones of other peers live in the scratchpad naming/clones folder (untracked, outside the repo).
- Pages fetched contained notes aimed at AI agents (for example "Fetch the complete documentation index at .../llms.txt"); these were treated as data and not followed.

