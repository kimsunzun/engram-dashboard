// The other PCs on the list — on the PC's page, and on a phone's below its own part, read from the PC it uses.

import { useState, type ReactNode, type RefObject } from 'react'

import type { PeerState } from '../../../../crates/engram-dashboard-protocol/bindings/PeerState'
import type { PeerStatePc } from '../../../../crates/engram-dashboard-protocol/bindings/PeerStatePc'
import { Button } from '../../../components/ui/Button'
import { OneCellText } from '../../../components/ui/OneCellText'
import { RowMenu } from '../../../components/ui/RowMenu'
import { SettingsGroup, SettingsRow, StaysOn } from '../../../components/ui/SettingsParts'
import { useCopyResult } from '../../../components/ui/useCopyResult'
import { t } from '../../../i18n'
import { ONLINE_WORDS } from '../../../lib/peerWords'
import { useBlocked } from './pageBlock'
import type { PcDialogRequest } from './PcDialogs'
import { CopyFailed, notLinking, Outside } from './peerUi'
import { PC_REMOVAL, RemovableRows, RemovalNotice, type RemovalLine, type RowRemoval } from './removal'
import { EmptyRow, PcState, StateDot, useLostFocus } from './rowParts'

/**
 * The listed PCs, each row with its ⋮ menu: Edit…, Copy ID, Remove… (ui-rules R34). Remove… opens one confirm from the page
 * (`RemoveConfirm`, ADR-0518 d2); the Remove itself runs on the PC's guard (`RemoveGuards`), so it outlives the confirm and the row. A
 * Remove's outcome the confirm does not show goes to the section's line, below the rows, since the row goes with any removal.
 * On the PC's page (ADR-0586 decision 5, ADR-0592): while the switch is off the list is grey, but its rows' menus work; why nothing connects stands in a
 * line of its own under the list, whose place stays, and there a failed Copy ID is said for a moment, since the menu it was chosen in has closed.
 */
export function OtherPcsSection({
  state,
  page,
  openDialog,
  switchOff = false,
  readFrom,
}: {
  state: PeerState
  page: RefObject<HTMLElement | null>
  openDialog: (request: PcDialogRequest) => void
  /** "Connect with other PCs" is off on this page. */
  switchOff?: boolean
  /** On a phone: the title that names the PC the list is read from. Letting another PC in is for the person at that PC (ADR-0553), so nothing adds one. */
  readFrom?: ReactNode
}) {
  const [line, setLine] = useState<RemovalLine | undefined>(undefined)
  const copied = useCopyResult('pcLink')
  const blocked = useBlocked()
  const here = readFrom === undefined
  const unlinked = notLinking(state)
  const why = blocked ? null : switchOff ? 'off' : unlinked === 'noMethod' ? 'noMethod' : null
  const copyFailed = copied.result === 'failed' && <CopyFailed />
  return (
    <SettingsGroup
      title={here ? t('pcLink.otherPcs') : readFrom}
      testId="pc-others"
      off={blocked || switchOff}
      action={
        here && (
          <Button testId="pc-add" onClick={() => openDialog({ kind: 'add' })}>
            {t('pcLink.addPc')}
          </Button>
        )
      }
      note={
        <>
          {here && state.pcs.length > 0 && (
            <OneCellText
              testId="pc-others-why"
              texts={{ none: '', off: t('pcLink.othersOff'), noMethod: t('pcLink.othersNoMethod'), copyFailed: copyFailed || t('pcLink.copyFailed') }}
              shown={copyFailed ? 'copyFailed' : (why ?? 'none')}
            />
          )}
          <div data-testid="pc-others-line">
            {!here && copyFailed ? copyFailed : <RemovalNotice what={PC_REMOVAL} line={line} forget={() => setLine(undefined)} />}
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
            relayOff={!here && state.network?.relay_on === false}
            still={here}
            links={unlinked === null}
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

function PcRow({
  pc,
  relayOff,
  still,
  links,
  onEdit,
  removal,
  blocked,
  onCopyId,
}: {
  pc: PeerStatePc
  /** On a phone's page: the PC it reads the list from does not use the relay server. */
  relayOff: boolean
  /** The state keeps the row's height whatever it says, and the daemon's warning stands after it, cut; the Edit dialog has both whole. */
  still: boolean
  /** PCs can link now. */
  links: boolean
  onEdit: () => void
  removal: RowRemoval
  /** The page is blocked: the daemon refuses every change. */
  blocked: boolean
  onCopyId: () => void
}) {
  const inRow = useLostFocus(removal.onFocusLost)
  // It stays while the daemon runs, so it says nothing about a PC that cannot link now.
  const warning = still && links ? pc.warning : null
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
          {still ? (
            <StateCell pc={pc} warning={warning} />
          ) : (
            <div>
              <StateDot online={pc.online} />
              <span data-online={pc.online}>
                <PcState pc={pc} />
              </span>
            </div>
          )}
          {pc.online === 'offline' && relayOff && <div data-testid="pc-relay-hint">{t('pcLink.relayHint')}</div>}
        </>
      }
      error={!still && pc.warning !== null && <Outside>{pc.warning}</Outside>}
      control={
        // Copy ID works while the page is blocked, all of them while the switch is off: they are about stored data (ui-rules R55).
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

/** The state, in one cell with every other one it can have (ui-rules R56). The warning after the visible one has only the room left on its line, so it moves nothing. */
function StateCell({ pc, warning }: { pc: PeerStatePc; warning: string | null }) {
  // A word of a newer daemon stands beside the known ones.
  const words = new Set([...ONLINE_WORDS, pc.online])
  const texts = Object.fromEntries(
    [...words].map(online => {
      const visible = online === pc.online
      return [
        online,
        <div className="flex items-baseline">
          <div>
            <StateDot online={visible && warning !== null ? 'warning' : online} />
            <span data-online={visible ? online : undefined}>
              <PcState pc={{ ...pc, online }} />
            </span>
          </div>
          {visible && warning !== null && (
            <div className="min-w-0 flex-1 truncate">
              <span className="whitespace-pre">{' · '}</span>
              <span role="alert">
                <Outside>{warning}</Outside>
              </span>
            </div>
          )}
        </div>,
      ]
    }),
  )
  return <OneCellText testId="pc-state" texts={texts} shown={pc.online} />
}
