// ADR-0535: key labels — the key shown next to a command is one that would run that command in that place, in VS Code's format
//   (`Ctrl+Shift+Y`, `Esc`, `Up`), not translated. The slot menu and the tooltips of the tab bar, the settings button and the preset editor
//   read them live from the keymap's rows.

import { useCallback, useLayoutEffect, useMemo, useState, useSyncExternalStore, type RefObject } from 'react'

import { keybindingsClient, type KeybindingsClient } from '../api/keybindingsClient'
import { getCommand, type Command } from '../commands/registry'
import { areaChain, chainTargetArgs, type ChainLink } from './areas'
import { landingRow } from './resolver'
import { defaultKeyRows, keymapIndex, userRowsOf, type KeyRow, type RowIndex } from './rows'

const WORDS = new Map<string, string>(Object.entries({
  ctrl: 'Ctrl',
  alt: 'Alt',
  shift: 'Shift',
  meta: 'Meta',
  escape: 'Esc',
  enter: 'Enter',
  tab: 'Tab',
  space: 'Space',
  backspace: 'Backspace',
  delete: 'Delete',
  home: 'Home',
  end: 'End',
  pageup: 'PageUp',
  pagedown: 'PageDown',
  insert: 'Insert',
  up: 'Up',
  down: 'Down',
  left: 'Left',
  right: 'Right',
}))

/** `ctrl+shift+y` → `Ctrl+Shift+Y`. */
export function keyLabel(key: string): string {
  return key
    .split('+')
    .map(part => WORDS.get(part) ?? part.toUpperCase())
    .join('+')
}

/** A tooltip with the key that runs its command there — `Title (Ctrl+T)` (VS Code), the title alone with none. */
export function withKey(title: string, key: string | null): string {
  return key === null ? title : `${title} (${key})`
}

/**
 * The target a place stands for, by argument name (`viewId`/`slotId`, `agentId`, `window`, or one a command takes such as
 * `tab.close`'s `view`): its value here, and `fallback` = the value the command itself uses when neither the row nor the chain gives
 * one (`tab.close` without `view` → the active tab) — only what the chain cannot know.
 */
export type PlaceTarget = Readonly<Record<string, { value: string; fallback?: string | null }>>

/**
 * Whether the run of `row` acts on this place, with the arguments the resolver gives it (`resolver.ts`): the row's own over the ones
 * the chain fills (`chainTargetArgs`), then the command's `fallback`. Each must equal the place's value; one left without a value
 * fails the place only when the command requires it (the key would fail there).
 */
function actsOn(row: KeyRow, cmd: Command, chain: readonly ChainLink[], target: PlaceTarget): boolean {
  const filled = chainTargetArgs(chain, cmd.placesContent === true)
  const required = cmd.help?.required ?? cmd.requires ?? []
  return Object.entries(target).every(([name, { value, fallback }]) => {
    const given = row.args?.[name] ?? filled[name] ?? fallback ?? undefined
    return given === undefined ? !required.includes(name) : given === value
  })
}

/**
 * The key to show for `commandId` in the place `chain` describes: each key that has a row for the command is resolved against the
 * chain (ignoring `when`) and kept if the row it lands on runs that command, or one whose key is shown for it (`Command.keyShownFor`), on this place's
 * `target` (default rows name no target);
 * the first kept wins — deepest area first, user rows latest first, then default rows in declaration order (so `chat.send` shows
 * `Enter`, not `Ctrl+Enter`). `null` = no key runs it there.
 */
export function keyForCommand(
  commandId: string,
  chain: readonly ChainLink[],
  rows: readonly KeyRow[],
  index: RowIndex,
  target: PlaceTarget = {},
): string | null {
  const cmd = getCommand(commandId)
  if (cmd === undefined) return null
  for (const link of chain) {
    const inArea = rows.filter(r => r.area === link.area && r.command === commandId)
    const ordered = [
      ...inArea.filter(r => r.user).sort((a, b) => b.order - a.order),
      ...inArea.filter(r => !r.user).sort((a, b) => a.order - b.order),
    ]
    for (const row of ordered) {
      // The row the key lands on, not the candidate row: an older row of the same command may be shadowed by one with other args.
      const landed = landingRow(chain, row.key, index)
      if (landed === null || landed.command === null) continue
      const same = landed.command === commandId || getCommand(landed.command)?.keyShownFor === commandId
      if (same && actsOn(landed, cmd, chain, target)) return row.key
    }
  }
  return null
}

/**
 * The label of the key to show for a command in a place (`chain`, `target`), `null` = none; `null` chain = the place is not known
 * yet.
 */
export type KeyLabelOf = (commandId: string, chain: readonly ChainLink[] | null, target?: PlaceTarget) => string | null

/**
 * [`keyForCommand`] over the live rows — the default rows and the user rows of `source`'s applied snapshot — as a label. The calling
 * component re-renders whenever a newer snapshot is applied (a set, a reset, a reload of the file), an open menu included.
 * `source` = the place a test plugs in a fake (ADR-0012); production reads the window's client, as the keymap does.
 */
export function useKeyLabels(source: KeybindingsClient = keybindingsClient): KeyLabelOf {
  const subscribe = useCallback((onChange: () => void) => source.subscribe(() => onChange()), [source])
  const snap = useSyncExternalStore(subscribe, () => source.snapshot())
  return useMemo(() => {
    const user = userRowsOf(snap).rows
    const rows = [...defaultKeyRows(), ...user]
    const index = keymapIndex(user)
    return (commandId, chain, target) => {
      if (chain === null) return null
      const key = keyForCommand(commandId, chain, rows, index, target)
      return key === null ? null : keyLabel(key)
    }
  }, [snap])
}

function sameChain(a: readonly ChainLink[] | null, b: readonly ChainLink[] | null): boolean {
  if (a === null || b === null) return a === b
  return a.length === b.length && a.every((link, i) => link.area === b[i].area && link.element === b[i].element)
}

/**
 * The area chain of a place, read after mount from the element `ref` holds (`place` maps it to the place's element) — `null` before
 * that and when there is no such element. With `watch`, it is read again whenever elements are added or removed under the node
 * `watch` returns (the place can be replaced under an open menu). `place` and `watch` are taken at mount.
 */
export function usePlaceChain(
  ref: RefObject<Element | null>,
  place: (mounted: Element) => Element | null = mounted => mounted,
  watch?: (mounted: Element) => Node | null,
): ChainLink[] | null {
  const [chain, setChain] = useState<ChainLink[] | null>(null)
  useLayoutEffect(() => {
    const mounted = ref.current
    if (mounted === null) return
    const read = () => {
      const el = place(mounted)
      const next = el === null ? null : areaChain(el)
      setChain(prev => (sameChain(prev, next) ? prev : next))
    }
    read()
    const root = watch?.(mounted)
    if (!root) return
    const observer = new MutationObserver(read)
    observer.observe(root, { childList: true, subtree: true })
    return () => observer.disconnect()
  }, [ref])
  return chain
}
