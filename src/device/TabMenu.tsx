// The menu a long press opens on a tab. With a mouse a tab has none: there it is dragged, and a double click renames it.
// ★The moves are the drag's own drop★ (`tab_drop`), aimed at the tab bar or at a side of a tab: the shell decides them as it decides a dropped tab.
// ADR-0296

import { useEffect, useRef, useState } from 'react'
import { PanelBottom, PanelLeft, PanelRight, PanelTop, type LucideIcon } from 'lucide-react'

import type { DockSide } from '../../src-tauri/bindings/DockSide'
import type { ViewMeta } from '../api/layoutTypes'
import { tabDropClient, type DropTo } from '../components/layout/dock/tabDrop'
import { succession } from '../components/layout/tabStrip/succession'
import ContextMenu, { type ContextMenuItem, type ContextMenuPlace } from '../components/ui/ContextMenu'
import { t } from '../i18n'
import { clearTabMoveFailure, reportTabMoveFailure } from './tabMoveFailure'

const SIDES: readonly { side: DockSide; label: () => string; Icon: LucideIcon }[] = [
  { side: 'Left', label: () => t('touch.sideLeft'), Icon: PanelLeft },
  { side: 'Right', label: () => t('touch.sideRight'), Icon: PanelRight },
  { side: 'Top', label: () => t('touch.sideTop'), Icon: PanelTop },
  { side: 'Bottom', label: () => t('touch.sideBottom'), Icon: PanelBottom },
]
/** The moved tab gets half of the tab it goes into. */
const SHARE = 0.5

export interface TabMenuProps {
  /** The window's label. */
  label: string
  tabs: readonly ViewMeta[]
  /** The pressed tab. */
  view: string
  /** The tab that was shown before the press. */
  before: string | null
  at: ContextMenuPlace
  onRename: () => void
  onCloseTab: () => void
  onClose: () => void
}

export default function TabMenu({ label, tabs, view, before, at, onRename, onCloseTab, onClose }: TabMenuProps) {
  const [choosingSide, setChoosingSide] = useState(false)
  /** The menu that is closing goes on to the sides. */
  const goesOn = useRef(false)
  const ids = tabs.map(tab => tab.id)
  const index = ids.indexOf(view)
  // The tab the mouse drag would show under the dragged one (`dock/dragOverride.ts`).
  const target = before !== null && before !== view && ids.includes(before) ? before : succession(ids, view)

  // The other tabs closed while the sides were asked: there is nothing left to go into.
  const nowhere = choosingSide && target === null
  useEffect(() => {
    if (nowhere) onClose()
  }, [nowhere, onClose])

  const drop = (to: DropTo) => {
    clearTabMoveFailure()
    tabDropClient.send({ drag: crypto.randomUUID(), view, from: label, initial: before, to }).then(
      reply => {
        if (reply.type === 'applied') return
        console.warn('[TabMenu] tab_drop not applied:', reply)
        reportTabMoveFailure(reply.type === 'rejected' ? reply.reason : reply.type)
      },
      (e: unknown) => {
        console.error('[TabMenu] tab_drop failed:', e)
        reportTabMoveFailure(e instanceof Error ? e.message : String(e))
      },
    )
  }

  if (choosingSide) {
    if (target === null) return null
    return (
      <ContextMenu
        key="sides"
        {...at}
        heading={t('touch.splitHeading', { name: tabs.find(tab => tab.id === target)?.name ?? '' })}
        items={SIDES.map(({ side, label: sideLabel, Icon }) => ({
          id: side,
          label: sideLabel(),
          icon: <Icon size={16} aria-hidden="true" />,
          onSelect: () => drop({ type: 'seam', target, anchor: { type: 'outer' }, side, share: SHARE }),
        }))}
        onClose={onClose}
        markerPrefix="tab-menu"
      />
    )
  }
  const items: ContextMenuItem[] = [
    { id: 'rename', label: t('touch.tabRename'), onSelect: onRename },
    { id: 'moveLeft', label: t('touch.tabMoveLeft'), separatorBefore: true, disabled: index <= 0, onSelect: () => drop({ type: 'tab_bar', index: index - 1 }) },
    { id: 'moveRight', label: t('touch.tabMoveRight'), disabled: index === ids.length - 1, onSelect: () => drop({ type: 'tab_bar', index: index + 1 }) },
  ]
  if (target !== null) {
    items.push({
      id: 'split',
      label: t('touch.tabIntoSplit'),
      onSelect: () => {
        goesOn.current = true
        setChoosingSide(true)
      },
    })
  }
  items.push({ id: 'close', label: t('touch.tabClose'), separatorBefore: true, onSelect: onCloseTab })
  return (
    <ContextMenu
      key="tab"
      {...at}
      items={items}
      onClose={() => {
        if (!goesOn.current) onClose()
      }}
      markerPrefix="tab-menu"
    />
  )
}
