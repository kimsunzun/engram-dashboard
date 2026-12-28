// The ⋮ above a filled slot (the strip is `LayoutLeaf`'s): a finger's way to the slot's menu — a long press on what a slot shows can mean something else there
//   (it selects chat text, a row has a menu of its own).

import { EllipsisVertical } from 'lucide-react'

import { IconButton } from '../components/ui/Button'
import type { ContextMenuPlace } from '../components/ui/ContextMenu'
import { useOpenerPress } from '../components/ui/openerPress'
import { t } from '../i18n'

export default function SlotMoreButton({ open, onOpen }: { open: boolean; onOpen: (at: ContextMenuPlace) => void }) {
  const opener = useOpenerPress(open)
  return (
    <IconButton
      label={t('ui.moreActions')}
      testId="slot-more"
      aria-haspopup="menu"
      aria-expanded={open}
      className="absolute top-0 right-0"
      onPointerDown={opener.onPointerDown}
      onClick={e => {
        if (opener.closes(e)) return
        const { left, top, right, bottom } = e.currentTarget.getBoundingClientRect()
        onOpen({ rect: { left, top, right, bottom } })
      }}
    >
      <EllipsisVertical aria-hidden="true" />
    </IconButton>
  )
}
