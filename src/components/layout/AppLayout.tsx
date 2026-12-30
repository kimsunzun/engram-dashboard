import { useEffect, useSyncExternalStore } from 'react'

import ConnectionNotice from './ConnectionNotice'
import NoticeOverlay from './NoticeOverlay'
import RestoreModal from './RestoreModal'
import StateFileNotice from './StateFileNotice'
import WindowLayout from './WindowLayout'
import { restoreClient, type RestoreClient } from '../../api/restoreClient'
import { isPhone } from '../../device/phone'
import { PhoneDialogs } from '../../device/PhoneDialogs'
import QuitHeldQuestion from '../preset/QuitHeldQuestion'
import { useDialogReturn } from '../ui/useDialogReturn'
import ApprovalPopup from '../../slots/settings/pcLink/ApprovalPopup'
import { PhoneLinkDialogHost } from '../../slots/settings/phoneLink/PhoneLinkDialogHost'
import { MAIN_WINDOW_LABEL } from '../../store/viewStore'

interface Props {
  /** The place where a test plugs in a fake (ADR-0012) — production uses the default. */
  restore?: RestoreClient
}

// ★No fixed chrome (ADR-0063)★: no left fixed Sidebar (AgentList mount) · bottom DiffPanel · StatusBar. The agent tree exists only as slot content and is absent at boot — placed through the empty slot menu or `layout.setSlotContent` (ADR-0222); being a slot it can be moved · split · closed · rearranged (§5 LLM control surface). StatusBar/DiffPanel were S0 view-stage remnants (0 real function) — reimplement if a real diff/status bar is needed.
// ★Single layout authority (ADR-0035 · 0057)★: the main canvas · SlotContextMenu · tree assignment all unify on viewStore (= a mirror of the backend ViewManager). main and popups mount the same WindowLayout, the same code path (D-2).
// ★The restore modal · state file notice · the held-quit draft question are attached only here★ — this route is main; `App` runs per window, so attaching there would block popouts too (TRD S21-storage §6-7 · the tree window was removed in ADR-0225). The first two read the same single state (`restoreClient` — one subscription · one pull). The approval popup is in every window, but what the daemon puts forward comes up only here (ADR-0468 · ADR-0586; `PopoutPage` mounts it `openedOnly`).
export default function AppLayout({ restore = restoreClient }: Props) {
  useEffect(() => restore.install(), [restore])
  const status = useSyncExternalStore(restore.subscribe, restore.status)
  const awaiting = status?.crash_copy === 'awaiting'
  // The first tab can have the focus before the question comes.
  useDialogReturn(awaiting)

  return (
    <>
      {/* ADR-0540: no `inert` here while the restore question asks — it would block the title row too; the modal stack blocks the rest. */}
      {/* The wrapping area = `WindowLayout`'s place. The notice layer attaches not to this area but to the area below the title bar inside `WindowLayout` (the same place on every screen). */}
      <div style={{ height: '100%', position: 'relative' }}>
        <WindowLayout
          label={MAIN_WINDOW_LABEL}
          notices={
            <NoticeOverlay
            // ADR-0276: the state file notice covers the layout without pushing it (the rejected alternative = a pushing flow block).
            // ADR-0277: the connection band is also covered in this layer (ADR-0180 amendment).
            // It covers below the title bar; the title bar itself is not covered (T-66).
            >
              {/* The connection band is at the very top — if it cannot attach to the daemon nothing else works, so it must be read first (session judgment). */}
              <ConnectionNotice actions />
              <StateFileNotice stateFile={status?.state_file} saves={status?.saves} />
            </NoticeOverlay>
          }
        />
      </div>
      {/* Draw the covering layer only while asking — if always laid down, even transparent it eats clicks beneath it. */}
      {awaiting && <RestoreModal status={status} onAnswer={restore.answer} />}
      <ApprovalPopup />
      {isPhone() && <PhoneLinkDialogHost />}
      {isPhone() && <PhoneDialogs />}
      {/* ADR-0338 decision 10: the quit held for drafts that could not be written asks here, in main. Nothing quits a phone. */}
      {!isPhone() && <QuitHeldQuestion />}
    </>
  )
}
