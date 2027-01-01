// The texts a node of the reference graph shows. The layout measures them (`nodeWidth.ts`) and the slot draws them, both from here, so a column is as
//   wide as what stands in it.

import type { GraphNodeKind, GraphNodeRow } from '../../api/busTypes'
import { t, type StringKey } from '../../i18n'
import { inUnusableMount, severalMounts, type GraphIndex } from './graphModel'

export interface NodeText {
  kindLabel: string
  /** The mount's state when the mount cannot be read, else the mount name when several mounts are shown, else null. */
  extra: string | null
  /** `extra` is a mount's state. */
  mountDown: boolean
  name: string
}

const KIND_TEXT = {
  Agent: 'referenceGraph.kindAgent',
  Preset: 'referenceGraph.kindPreset',
  Instruction: 'referenceGraph.kindInstruction',
  Skill: 'referenceGraph.kindSkill',
  Hook: 'referenceGraph.kindHook',
  Settings: 'referenceGraph.kindSettings',
  Folder: 'referenceGraph.kindFolder',
  Missing: 'referenceGraph.kindMissing',
  Unknown: 'referenceGraph.kindUnknown',
} as const satisfies Record<GraphNodeKind, StringKey>

export function kindText(kind: GraphNodeKind): string {
  return t(KIND_TEXT[kind])
}

export function mountStateText(state: string | undefined): string {
  if (state === 'missing') return t('referenceGraph.mountMissing')
  if (state === 'unreadable') return t('referenceGraph.mountUnreadable')
  return t('referenceGraph.mountUnavailable')
}

/** The texts of `row` in the current UI language; `several` = `severalMounts(g)`. */
export function nodeText(g: GraphIndex, row: GraphNodeRow, several: boolean): NodeText {
  const mountDown = inUnusableMount(row)
  const extra = mountDown
    ? mountStateText(row.mount ? g.mountState.get(row.mount) : undefined)
    : several && row.mount
      ? row.mount
      : null
  return { kindLabel: kindText(row.kind), extra, mountDown, name: row.name }
}

/** Whether the nodes of `a` and `b`, which hold the same ids, show the same texts. */
export function sameTexts(a: GraphIndex, b: GraphIndex): boolean {
  const severalA = severalMounts(a)
  const severalB = severalMounts(b)
  for (const [id, row] of b.nodes) {
    const was = nodeText(a, a.nodes.get(id)!, severalA)
    const is = nodeText(b, row, severalB)
    if (was.name !== is.name || was.kindLabel !== is.kindLabel || was.extra !== is.extra) return false
  }
  return true
}
