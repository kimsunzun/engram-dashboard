// "Open terminals…": shows a plain terminal again that runs on without a slot, in the right-clicked empty slot. On a phone it is the way to any terminal: the list
//   has all of them, and one may stand in several slots. The picker itself is `SlotPicker.tsx`.
// ADR-0603

import { reportClickFailure } from '../../commands/dispatch'
import { SHOW_OPEN_TERMINAL } from '../../commands/terminalSlotCommands'
import { isPhone } from '../../device/phone'
import { t } from '../../i18n'
import { perLanguage } from '../../i18n/intlLocale'
import type { SlotPickerTarget } from '../../store/slotPickerStore'
import { useTerminalPickerStore } from '../../store/terminalPickerStore'
import { openTerminalHere } from './openTerminalHere'
import { shellName } from './shellName'
import SlotPicker, { type SlotPickerRow } from './SlotPicker'
import { useOfferedTerminals } from './unshownTerminals'

// ADR-0373: in the locale of the UI language.
const openedAt = perLanguage(
  locale => new Intl.DateTimeFormat(locale, { month: 'numeric', day: 'numeric', hour: '2-digit', minute: '2-digit', hourCycle: 'h23' }),
)

const show = (terminalId: string, { viewId, slotId }: SlotPickerTarget): Promise<boolean> =>
  openTerminalHere(viewId, slotId, { terminalId }).then(
    () => true,
    (e: unknown) => {
      reportClickFailure(SHOW_OPEN_TERMINAL, e)
      return true
    },
  )

export default function OpenTerminalsPicker() {
  const open = useTerminalPickerStore(s => s.target !== null)
  const terminals = useOfferedTerminals(!open)
  const rowsFor = (query: string): SlotPickerRow[] => {
    const searched = query.trim().toLowerCase()
    return (terminals ?? [])
      .map(({ id, shell, cwd, opened_at }) => ({
        id,
        name: shellName(shell),
        detail: cwd,
        aside: openedAt().format(opened_at),
        tip: cwd,
      }))
      .filter(({ name, detail }) => name.toLowerCase().includes(searched) || detail.toLowerCase().includes(searched))
  }
  return (
    <SlotPicker
      store={useTerminalPickerStore}
      testId="open-terminals-picker"
      marker="terminal"
      label={t('terminal.pickerLabel')}
      searchLabel={t('terminal.pickerSearch')}
      rowsFor={rowsFor}
      empty={terminals === null ? '' : terminals.length === 0 ? t(isPhone() ? 'terminal.noneOnPc' : 'terminal.noneWithoutSlot') : t('agent.noCandidates')}
      onChoose={show}
    />
  )
}
