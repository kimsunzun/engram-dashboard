// The other PCs on the list — on the PC's page, and on a phone's below its own part, read from the PC it uses.

import { useState, type ReactNode, type RefObject } from 'react'

import type { PeerState } from '../../../../crates/engram-dashboard-protocol/bindings/PeerState'
import type { PeerStatePc } from '../../../../crates/engram-dashboard-protocol/bindings/PeerStatePc'
import { Button } from '../../../components/ui/Button'
import { RowMenu } from '../../../components/ui/RowMenu'
import { SettingsGroup, SettingsRow, StaysOn } from '../../../components/ui/SettingsParts'
import { useCopyResult } from '../../../components/ui/useCopyResult'
import { t } from '../../../i18n'
import { useBlocked } from './pageBlock'
import type { PcDialogRequest } from './PcDialogs'
import { CopyFailed, OnlineWord, Outside, pcsMayLink, Sentence } from './peerUi'
import { PC_REMOVAL, RemovableRows, RemovalNotice, type RemovalLine, type RowRemoval } from './removal'
import { ago, EmptyRow, StateDot, useLostFocus } from './rowParts'

/**
 * The listed PCs, each row with its ⋮ menu: Edit…, Copy ID, Remove… (ui-rules R34). Remove… opens one confirm from the page
 * (`RemoveConfirm`, ADR-0518 d2); the Remove itself runs on the PC's guard (`RemoveGuards`), so it outlives the confirm and the row. A
 * Remove's outcome the confirm does not show goes to the section's line, below the rows, since the row goes with any removal. A failed Copy ID is
 * said there for a moment, over it: the menu it was chosen in has closed.
 */
export function OtherPcsSection({
  state,
  page,
  openDialog,
  readFrom,
}: {
  state: PeerState
  page: RefObject<HTMLElement | null>
  openDialog: (request: PcDialogRequest) => void
  /** On a phone: the title that names the PC the list is read from. Letting another PC in is for the person at that PC (ADR-0553), so nothing adds one. */
  readFrom?: ReactNode
}) {
  const [line, setLine] = useState<RemovalLine | undefined>(undefined)
  const copied = useCopyResult('pcLink')
  const blocked = useBlocked()
  const here = readFrom === undefined
  return (
    <SettingsGroup
      title={here ? t('pcLink.otherPcs') : readFrom}
      testId="pc-others"
      off={blocked}
      action={
        here && (
          <Button testId="pc-add" onClick={() => openDialog({ kind: 'add' })}>
            {t('pcLink.addPc')}
          </Button>
        )
      }
      note={
        <>
          {here && !blocked && !pcsMayLink(state) && <div data-testid="pc-turn-on-hint">{t('pcLink.turnOnHint')}</div>}
          <div data-testid="pc-others-line">
            {copied.result === 'failed' ? <CopyFailed /> : <RemovalNotice what={PC_REMOVAL} line={line} forget={() => setLine(undefined)} />}
          </div>
        </>
      }
    >
      {state.pcs.length === 0 && <EmptyRow>{t('pcLink.noPcs')}</EmptyRow>}
      <RemovableRows what={PC_REMOVAL} entries={state.pcs} page={page} showLine={setLine}>
        {(pc, removal) => (
          <PcRow
            key={pc.id}
            pc={pc}
            relayOff={state.network?.relay_on === false}
            onEdit={() => openDialog({ kind: 'edit', id: pc.id })}
            removal={removal}
            blocked={blocked}
            onCopyId={() => copied.copy(pc.id)}
          />
        )}
      </RemovableRows>
    </SettingsGroup>
  )
}

/** One state for a PC row: the page's words for connected, waiting for the other PC and disconnected, the daemon's words for the rest. */
function PcState({ pc }: { pc: PeerStatePc }) {
  switch (pc.online) {
    case 'online':
      return <>{t('pcLink.stateConnected')}</>
    case 'refused':
      return <Sentence text={t('pcLink.stateRequested', { name: '{name}' })} values={{ name: pc.name }} />
    case 'offline':
      return (
        <>
          {t('pcLink.stateDisconnected')}
          {pc.last_connected_ms !== null && ` · ${t('pcLink.lastConnected', { when: ago(pc.last_connected_ms) })}`}
        </>
      )
    default:
      return <OnlineWord word={pc.online} />
  }
}

function PcRow({
  pc,
  relayOff,
  onEdit,
  removal,
  blocked,
  onCopyId,
}: {
  pc: PeerStatePc
  /** This PC does not use the relay server. */
  relayOff: boolean
  onEdit: () => void
  removal: RowRemoval
  /** The page is blocked: the daemon refuses every change. */
  blocked: boolean
  onCopyId: () => void
}) {
  const inRow = useLostFocus(removal.onFocusLost)
  return (
    <SettingsRow
      data-pc={pc.id}
      name={
        <span ref={inRow}>
          <Outside>{pc.name}</Outside>
        </span>
      }
      description={
        <>
          <StateDot online={pc.online} />
          <span data-online={pc.online}>
            <PcState pc={pc} />
          </span>
          {/* ui-rules R31: nothing tells whether that PC is on another network, so the row says when it matters. */}
          {pc.online === 'offline' && relayOff && <div data-testid="pc-relay-hint">{t('pcLink.relayHint')}</div>}
        </>
      }
      error={pc.warning !== null && <Outside>{pc.warning}</Outside>}
      control={
        // Copy ID works while the page is blocked.
        <StaysOn>
          <RowMenu
            testId="pc-more"
            label={t('ui.moreActionsFor', { name: pc.name })}
            markerPrefix="pc-menu"
            items={[
              { id: 'edit', label: t('pcLink.edit'), disabled: blocked, onSelect: onEdit },
              { id: 'copy-id', label: t('pcLink.copyId'), onSelect: onCopyId },
              { id: 'remove', label: t('pcLink.removeItem'), danger: true, separatorBefore: true, disabled: removal.off || blocked, onSelect: removal.ask },
            ]}
          />
        </StaysOn>
      }
    />
  )
}
