// The Phones group of the PC connection page (ADR-0552): the switch, and the phones that may connect. ★How a phone comes onto the list is not here★ —
//   it is among those that ask (`knocks.tsx`), and [Add] there opens `AddPhoneDialog.tsx`.

import { useState, type ReactNode, type RefObject } from 'react'

import type { PeerState } from '../../../../crates/engram-dashboard-protocol/bindings/PeerState'
import type { PeerStatePhone } from '../../../../crates/engram-dashboard-protocol/bindings/PeerStatePhone'
import { OneCellText } from '../../../components/ui/OneCellText'
import { RowMenu } from '../../../components/ui/RowMenu'
import { SettingsGroup, SettingsRow } from '../../../components/ui/SettingsParts'
import { t } from '../../../i18n'
import { useBlocked } from './pageBlock'
import type { PcDialogRequest } from './PcDialogs'
import { Outside } from './peerUi'
import { PHONE_REMOVAL, RemovableRows, RemovalNotice, type RemovalLine, type RowRemoval } from './removal'
import { Disconnected, EmptyRow, StateDot, useLastKnown, useLostFocus } from './rowParts'

export function PhonesSection({
  state,
  page,
  openDialog,
  access,
  accessNotSaved,
}: {
  state: PeerState
  page: RefObject<HTMLElement | null>
  openDialog: (request: PcDialogRequest) => void
  /** The row of the switch "Allow phones to connect". */
  access: ReactNode
  /** It was switched off for this run only. */
  accessNotSaved: boolean
}) {
  const [line, setLine] = useState<RemovalLine | undefined>(undefined)
  const blocked = useBlocked()
  const phones = state.phones ?? []
  return (
    <SettingsGroup
      title={t('phones.title')}
      testId="phones"
      off={blocked}
      note={
        <>
          {accessNotSaved && (
            <div role="status" data-testid="phone-access-not-saved">
              {t('phones.accessNotSaved')}
            </div>
          )}
          <div data-testid="phones-line">
            <RemovalNotice what={PHONE_REMOVAL} line={line} forget={() => setLine(undefined)} />
          </div>
        </>
      }
    >
      {access}
      {phones.length === 0 && <EmptyRow>{t('phones.none')}</EmptyRow>}
      <RemovableRows what={PHONE_REMOVAL} entries={phones} page={page} showLine={setLine}>
        {(phone, removal) => (
          <PhoneRow key={phone.id} phone={phone} onRename={() => openDialog({ kind: 'renamePhone', id: phone.id })} removal={removal} />
        )}
      </RemovableRows>
    </SettingsGroup>
  )
}

function stateLine(online: string, text: ReactNode): ReactNode {
  return (
    <>
      <StateDot online={online} />
      <span data-online={online}>{text}</span>
    </>
  )
}

function PhoneRow({ phone, onRename, removal }: { phone: PeerStatePhone; onRename: () => void; removal: RowRemoval }) {
  const inRow = useLostFocus(removal.onFocusLost)
  const online = phone.connected ? 'online' : 'offline'
  const lastKnown = useLastKnown(phone.last_connected_ms)
  return (
    <SettingsRow
      data-phone={phone.id}
      name={
        <span ref={inRow}>
          <Outside>{phone.name}</Outside>
        </span>
      }
      description={
        <OneCellText
          texts={{
            online: stateLine('online', t('pcLink.stateConnected')),
            offline: stateLine('offline', <Disconnected lastConnectedMs={phone.last_connected_ms} />),
            lastKnown: lastKnown === phone.last_connected_ms ? '' : stateLine('offline', <Disconnected lastConnectedMs={lastKnown} />),
          }}
          shown={online}
          testId="phone-state"
        />
      }
      control={
        <RowMenu
          testId="phone-more"
          label={t('ui.moreActionsFor', { name: phone.name })}
          markerPrefix="phone-menu"
          items={[
            { id: 'rename', label: t('phones.rename'), onSelect: onRename },
            { id: 'remove', label: t('pcLink.removeItem'), danger: true, separatorBefore: true, disabled: removal.off, onSelect: removal.ask },
          ]}
        />
      }
    />
  )
}
