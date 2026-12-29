// ADR-0526: the keymap's areas — the one table of area values and their DOM markers, and the area chain derived from DOM focus.
//   A marker attribute on a component points back at this table; adding or renaming an area is an edit here (and at that marker).
//   DOM focus decides the area, not the shell's focused slot; the shell's focused slot is only the target fallback (`resolver.ts`).

import { matchDeclaredSpelling } from '../commands/enumArg'
import { FOCUS_SCOPE_ATTR, LIBRARY_SLOT_ATTR, PRESET_EDITOR_SCOPE } from '../commands/focusScope'

/**
 * Area names — the single place they are spelled. `tabbar` is pending a user decision (it may become `tab`): renaming it is this one
 * value. Composite values (`<owner> > textInput`) are built from these.
 */
export const AREA = {
  global: 'global',
  tabbar: 'tabbar',
  agentlist: 'agentlist',
  slot: 'slot',
  terminal: 'terminal',
  chat: 'chat',
  referenceGraph: 'referenceGraph',
  libraryScreen: 'libraryScreen',
  presetEditor: 'presetEditor',
  popup: 'popup',
  textInput: 'textInput',
} as const

type BaseArea = (typeof AREA)[keyof typeof AREA]

/** ADR-0526 decision 3: composite areas exist only for these owners. */
const COMPOSITE_OWNERS = [AREA.chat, AREA.tabbar, AREA.agentlist] as const
type CompositeOwner = (typeof COMPOSITE_OWNERS)[number]

export type AreaValue = BaseArea | `${CompositeOwner} > ${typeof AREA.textInput}`

function composite(owner: CompositeOwner): AreaValue {
  return `${owner} > ${AREA.textInput}`
}

/** Every area value a row may name — the table spelling `matchArea` folds to. */
export const AREA_VALUES: readonly AreaValue[] = [...Object.values(AREA), ...COMPOSITE_OWNERS.map(composite)]

/**
 * The table spelling of an area value from a file row or an argument: an exact match, else a match ignoring letter case — nothing else
 * is folded (ADR-0526 decision 4, the enum-word rule of `enumArg.ts`). `undefined` = unknown area.
 */
export function matchArea(raw: unknown): AreaValue | undefined {
  return matchDeclaredSpelling(raw, AREA_VALUES)
}

/** The `slot` area's marker — a slot's frame (`LayoutLeaf.tsx`); focus return falls back into it (`components/ui/returnFocus.ts`). */
export const SLOT_FRAME_SELECTOR = '.engram-slot-frame[data-slot-id]'

/**
 * Element areas and their markers, checked on each ancestor of the key target. A component's marker attribute carries a one-line
 * comment pointing here.
 */
const MARKERS: readonly { area: BaseArea; selector: string }[] = [
  { area: AREA.terminal, selector: '.xterm' },
  { area: AREA.chat, selector: '[data-rich-live]' },
  { area: AREA.referenceGraph, selector: '[data-reference-graph]' },
  { area: AREA.libraryScreen, selector: `[${LIBRARY_SLOT_ATTR}]` },
  // The editor's root, and its detail card in the window's top layer (`DetailFlyout.tsx`).
  { area: AREA.presetEditor, selector: `[${FOCUS_SCOPE_ATTR}="${PRESET_EDITOR_SCOPE}"]` },
  { area: AREA.popup, selector: '[data-engram-overlay]' },
  { area: AREA.agentlist, selector: '[data-agent-list]' },
  { area: AREA.tabbar, selector: '[data-window-label]' },
  { area: AREA.slot, selector: SLOT_FRAME_SELECTOR },
]

/** The markers of the areas a slot's content can hold — every element area but `slot` itself and the transient `popup`. */
const CONTENT_AREA_SELECTOR = MARKERS.filter(m => m.area !== AREA.slot && m.area !== AREA.popup)
  .map(m => m.selector)
  .join(', ')

/**
 * The innermost keyboard-area element at or under `root` — following the first content-area marker at each level (a terminal's
 * `.xterm`, the graph's canvas, a chat root, the agent tree root, a preset editor's root, a library screen's root when no editor is
 * open in it); `null` = none. A slot menu's key labels read their place from it.
 */
export function innermostAreaElement(root: Element): Element | null {
  let found: Element | null = root.matches(CONTENT_AREA_SELECTOR) ? root : null
  for (let next = root.querySelector(CONTENT_AREA_SELECTOR); next !== null; next = next.querySelector(CONTENT_AREA_SELECTOR)) {
    found = next
  }
  return found
}

/** The popup area's marker — `popup.close` asks whether a target is inside any popup, and `agent.interrupt`'s `when` whether one is open (ADR-0237). */
export const POPUP_SELECTOR = '[data-engram-overlay]'

/** ADR-0066: a slot frame whose content is a content slot (`isContentSlot`) carries this marker (`LayoutLeaf.tsx`). */
export const CONTENT_SLOT_ATTR = 'data-content-slot'

export interface ChainLink {
  area: AreaValue
  /** The area's element; `global`'s is the document. */
  element: Element | Document
}

function isTextInput(el: Element): boolean {
  const tag = el.tagName
  if (tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT') return true
  // `isContentEditable` is the effective editability (inheritance and a `contenteditable="false"` island included) — do not
  //   replace it with a `closest('[contenteditable]')` test, which crosses a "false" island.
  return (el as HTMLElement).isContentEditable === true
}

/** Whether `target` takes typed keys — a text input or a terminal: a command that leaves those keys alone says so in its `when`. */
export function isTypingTarget(target: Element | null): boolean {
  return target !== null && (isTextInput(target) || target.closest('.xterm') !== null)
}

/**
 * The area chain of a key target, deepest first, ending with `global` (ADR-0526 decisions 2–3). A text input (not inside a terminal)
 * is deeper than the area holding it: `<owner> > textInput → textInput → <owner> → …` for the composite owners, `textInput → <owner>
 * → …` for any other, `textInput → slot → global` with no owner. Each area appears once, with its deepest element.
 */
export function areaChain(target: Element | null): ChainLink[] {
  const links: ChainLink[] = []
  const seen = new Set<AreaValue>()
  for (let el: Element | null = target; el !== null; el = el.parentElement) {
    for (const { area, selector } of MARKERS) {
      if (!seen.has(area) && el.matches(selector)) {
        seen.add(area)
        links.push({ area, element: el })
      }
    }
  }
  if (target !== null && isTextInput(target) && !seen.has(AREA.terminal)) {
    const owner = links.find(l => l.area !== AREA.slot)?.area
    const head: ChainLink[] = [{ area: AREA.textInput, element: target }]
    if (owner !== undefined && (COMPOSITE_OWNERS as readonly AreaValue[]).includes(owner)) {
      head.unshift({ area: composite(owner as CompositeOwner), element: target })
    }
    links.unshift(...head)
  }
  links.push({ area: AREA.global, element: target?.ownerDocument ?? document })
  return links
}

/** Argument names a key press can fill from the chain (or from the focused-slot fallback). */
export const TARGET_ARG_NAMES = ['slotId', 'viewId', 'agentId', 'window'] as const

/**
 * Target arguments from the chain's areas, the deepest area winning a duplicate name. `placesContent` commands do not take a slot
 * frame that is not a content slot (ADR-0066) — the caller's focused-slot fallback applies to them there.
 */
export function chainTargetArgs(chain: readonly ChainLink[], placesContent: boolean): Record<string, string> {
  const args: Record<string, string> = {}
  const put = (name: string, value: string | null | undefined): void => {
    if (value && args[name] === undefined) args[name] = value
  }
  for (const { area, element } of chain) {
    if (!(element instanceof Element)) continue
    switch (area) {
      case AREA.tabbar:
        put('window', element.getAttribute('data-window-label'))
        break
      case AREA.slot: {
        if (placesContent && !element.hasAttribute(CONTENT_SLOT_ATTR)) break
        const slotId = element.getAttribute('data-slot-id')
        const viewId = element.parentElement?.closest('[data-view-id]')?.getAttribute('data-view-id')
        if (slotId && viewId && args.slotId === undefined) {
          args.slotId = slotId
          args.viewId = viewId
        }
        break
      }
      case AREA.chat:
        put('agentId', element.getAttribute('data-agent-id'))
        break
      case AREA.terminal:
        put('agentId', element.closest('[data-agent-id]')?.getAttribute('data-agent-id'))
        break
    }
  }
  return args
}
