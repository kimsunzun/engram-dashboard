// What the page keeps per slot content kind — one row each, so a kind of the shell's `SlotContent` without a row does not compile.
// The rows stay hard-coded: a kind is still a variant of that union, not an entry a feature registers (ADR-0428). What a kind draws is
//   `filledSlot` in `LayoutLeaf.tsx`, which does not compile without the kind either.
// ADR-0060

import type { SlotContent } from './layoutTypes'

type SlotContentType = SlotContent['type']

interface KindRow {
  /** What is wrong with the fields a `layout.setSlotContent` caller sent, or null. The shape only — which values it takes is the shell's to say. A row's `null` = the kind has no fields. */
  fieldError: ((content: Record<string, unknown>) => string | null) | null
  /** "Monitor agent" is offered on the slot: a running agent may take its place (ADR-0067). */
  takesAgent: boolean
  /** The slot shows nothing but what the PC's daemon answers — with no PC added it says so instead. An agent slot is not one: it can keep the view it drew. */
  readsPc: boolean
}

export const USAGE_SHOW_FIELDS = ['show_claude', 'show_codex'] as const

const requiresText = (kind: SlotContentType, field: string) => (content: Record<string, unknown>) => {
  const value = content[field]
  return typeof value === 'string' && value.length > 0 ? null : `${kind} variant requires a string ${field}`
}

export const SLOT_CONTENT_KINDS: Record<SlotContentType, KindRow> = {
  empty: { fieldError: null, takesAgent: true, readsPc: false },
  agent: { fieldError: requiresText('agent', 'agent_id'), takesAgent: true, readsPc: false },
  agent_list: { fieldError: null, takesAgent: false, readsPc: false },
  usage: {
    // A missing field is no error — the command fills it with the slot's current value (`mergeUsageShows`).
    fieldError: content => {
      const bad = USAGE_SHOW_FIELDS.find(field => content[field] !== undefined && typeof content[field] !== 'boolean')
      return bad === undefined ? null : `${bad} of the usage variant must be a boolean`
    },
    takesAgent: false,
    readsPc: false,
  },
  reference_graph: { fieldError: null, takesAgent: false, readsPc: true },
  // ADR-0462: the shell refuses a tab it does not open and lists the ones it does.
  settings: { fieldError: requiresText('settings', 'tab'), takesAgent: false, readsPc: false },
  library: {
    // ADR-0428: the shell refuses a number outside 1–4 and one another slot shows.
    fieldError: content => (Number.isInteger(content.number) ? null : 'library variant requires an integer number'),
    takesAgent: false,
    readsPc: true,
  },
  agent_presets: { fieldError: requiresText('agent_presets', 'agent_id'), takesAgent: false, readsPc: true },
  // ADR-0603: the shell refuses it as content (it is opened). An agent here would end the program in it; it keeps the view it drew, as an agent's slot.
  terminal: { fieldError: requiresText('terminal', 'terminal_id'), takesAgent: false, readsPc: false },
}

/** Every kind, in the order and the spelling declared above. */
export const SLOT_CONTENT_TYPES = Object.keys(SLOT_CONTENT_KINDS) as SlotContentType[]
