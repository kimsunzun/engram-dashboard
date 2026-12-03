// The one frontend place that names agent harness ids (TRD S52.3 §3.5): the display of each known id (title · marker · panel tone class) and the
//   ids the existing create commands route to. Everything else reads a harness id as an opaque word and asks here how to show it.
// ★Notation, not renderer★: who you talk to (title · marker · tone), not what to draw — renderer selection stays the single field
//   `capabilities.output.structured` (`api/types.ts` AgentLaunch).
// ★No control surface added★: display values derived from the profile's launch — no setting, no screen state, no command; the way to change
//   it is the profile itself. ADR-0265 replaced ADR-0167 decision 1 (display state = "data + re-read"); the `brand` token goes out to the DOM
//   for automation to read.
// ★Colours are not here★: they stay per-theme CSS variables (`styles/theme.css` vendor block · `components/slot/richBranding.css` tints,
//   e-ink neutral); this file names only the class that selects them.

import type { ComponentType } from 'react'

import type { AgentLaunch } from '../api/types'
import { ClaudeMascot } from './ClaudeMascot'
import { CodexMascot } from './CodexMascot'

/** The built-in harness ids the existing create commands route to (`agentlist.createAgent` · `createTerminal` · `createJson` → claude, `createCodex` · `createCodexJson` → codex). */
export const BUILTIN_HARNESS = { claude: 'claude', codex: 'codex' } as const

/** The harness a create command of this window starts when its caller names none — `slot.createAgentHere` and the claude create-menu commands. The frontend `agent.spawn` has no default (ADR-0448). */
export const DEFAULT_HARNESS: string = BUILTIN_HARNESS.claude

export interface HarnessDisplay {
  /**
   * Stable token on the DOM observation surface (tests · CDP · LLM selectors): the harness id. The marker is an svg (no text) and title and marker
   * both fold once a conversation starts (ADR-0145 empty state), so this token is the only basis for observation.
   * ★Never change an existing token★ (same discipline as `shape` of statusGlyph) — selectors hang on `claude` · `codex`.
   */
  brand: string
  /** Empty-state title. ★Not a translation target★ — a product name used as is (ADR-0145 kept "Claude Code" outside i18n); an unknown id shows itself. */
  title: string
  /** Empty-state marker component; `null` = no marker (an unknown id). Shape and color are owned by each marker file. */
  Mascot: ComponentType | null
  /**
   * Panel tone class (`richBranding.css`); `''` = no tone. ★Applied to the root only★ — editing `:root` would tint all three themes · every slot · even the terminal.
   */
  tintClass: string
}

const KNOWN = new Map<string, HarnessDisplay>([
  [
    BUILTIN_HARNESS.claude,
    {
      brand: BUILTIN_HARNESS.claude,
      title: 'Claude Code',
      Mascot: ClaudeMascot,
      // No tone = the look as before; adding a claude tone here changes every existing screen.
      tintClass: '',
    },
  ],
  [
    BUILTIN_HARNESS.codex,
    {
      brand: BUILTIN_HARNESS.codex,
      // The product name is "Codex", not the surface name "Codex CLI": the same harness comes up as an interactive TUI and a resident JSON server (codex app-server).
      title: 'Codex',
      Mascot: CodexMascot,
      tintClass: 'rich-tint-codex',
    },
  ],
])

/** The harness id a launch starts — `null` for a plain program or no launch. */
export function launchHarness(launch: AgentLaunch | null | undefined): string | null {
  return launch?.kind === 'Harness' ? launch.harness : null
}

/**
 * Harness id → notation.
 * ★No id (no profile · a plain program) → the default harness's notation (regression-free)★: paths with no profile really exist (ad-hoc sessions ·
 *   unit mocks — see the `profiles?.` comment in `RichSlot`); a neutral notation there would change every panel that looks like claude now.
 * ★An id this file does not know → a neutral look★: the id as the title, no marker, no tone — a plugin harness is not dressed as a built-in one.
 */
export function harnessDisplay(harness: string | null | undefined): HarnessDisplay {
  if (harness == null) return KNOWN.get(DEFAULT_HARNESS)!
  return KNOWN.get(harness) ?? { brand: harness, title: harness, Mascot: null, tintClass: '' }
}
