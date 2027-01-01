// A switch and a typed field of the connection pages, each over its own `SettingSend` (ADR-0548).

import type { ReactNode } from 'react'

import { drawn } from '../../../components/layout/terminalFocus'
import { BOTTOM_RIGHT_COLUMN_ATTR } from '../../../components/ui/BottomRightColumn'
import { TextField } from '../../../components/ui/Field'
import { isUnderModal } from '../../../components/ui/modalStack'
import type { SettingsRowField } from '../../../components/ui/SettingsParts'
import { Spinner } from '../../../components/ui/Spinner'
import { Switch } from '../../../components/ui/Switch'
import { t } from '../../../i18n'
import { POPUP_SELECTOR } from '../../../keymap/areas'
import type { SettingFields } from '../settingSender'
import type { SettingSend } from '../useSettingSend'
import { problemWords, refusedValue } from './peerUi'

/** Where a switch stands once its value is known: nothing beside it moves then. */
export function SwitchPlace() {
  return (
    <>
      <span className="w-4 flex-none" />
      <span aria-hidden className="ui-switch invisible" />
    </>
  )
}

/** The spinner of a switch that has waited a while stands before it, in a place kept for it: neither the switch nor the row's words move. */
export function BusySwitch<F extends SettingFields>({
  control,
  checked,
  labelledBy,
  describedBy,
  testId,
  onChange,
}: {
  control: SettingSend<F>
  checked: boolean
  labelledBy: string
  describedBy?: string
  testId: string
  onChange: (on: boolean) => void
}) {
  return (
    <>
      <span className="inline-flex w-4 flex-none">{control.showing && <Spinner />}</span>
      <Switch checked={checked} busy={control.waiting} aria-labelledby={labelledBy} aria-describedby={describedBy} testId={testId} onChange={onChange} />
    </>
  )
}

/** What a person has to correct after the last send of `field`, until it is typed in again; `null` = nothing here. */
export function valueProblem<F extends SettingFields>(control: SettingSend<F>, field: keyof F & string): string | null {
  const problem = control.problem?.fields.includes(field) ? control.problem : null
  return refusedValue(problem, field) ?? problemWords(problem)
}

/** What a field's blur goes to that gives the focus back: the window's popups, a menu over the field. */
const BESIDE_THE_FIELD = `[${BOTTOM_RIGHT_COLUMN_ATTR}], ${POPUP_SELECTOR}`

/**
 * Whether the blur of `field` towards `to` is the person leaving it: not when its window lost the focus, nor for a dialog, a popup or a menu, nor once its tab
 * or slot is hidden, which an agent can do too. A press elsewhere, also on another tab, blurs it while it is still drawn.
 */
function isLeft(field: Element, to: EventTarget | null): boolean {
  if (document.activeElement === field || isUnderModal(field) || !drawn(field)) return false
  return !(to instanceof Element && to.closest(BESIDE_THE_FIELD) !== null)
}

/**
 * A typed setting: Enter or leaving it sends what it shows, as long as the daemon does not have it (ADR-0548) — also a value that a send before lost, which
 * goes again only when the field was really left ([`isLeft`]). ★A value refused for what it is goes again by Enter only★: leaving it there would be refused
 * the same way. What is wrong with it is said by its caller ([`valueProblem`]).
 */
export function SentField<F extends SettingFields>({
  control,
  field,
  ...rest
}: {
  control: SettingSend<F>
  field: keyof F & string
  /** Drawn under the field. */
  error?: ReactNode
  /** The row says what is wrong (`SettingsRowField.error`). */
  invalid?: boolean
  testId: string
  id?: string
  placeholder?: string
  inputMode?: 'numeric'
  'aria-labelledby'?: string
  'aria-describedby'?: string
}) {
  return (
    <TextField
      {...rest}
      spellCheck={false}
      value={String(control.shown(field) ?? '')}
      onChange={e => control.type(field, e.target.value)}
      // A value the page itself refuses (`Host.refuses`) is never sent.
      onBlur={e => control.commit(refusedValue(control.problem, field) === null && isLeft(e.currentTarget, e.relatedTarget))}
      onKeyDown={e => {
        // An Enter that confirms IME composition (isComposing, keyCode 229 in WebView2) is not a commit — as `RichSlot`'s input. Nor is a held one again.
        if (e.key === 'Enter' && !e.repeat && !(e.nativeEvent.isComposing || e.keyCode === 229)) control.commit(true)
      }}
    />
  )
}

/** The address of a relay or lookup server, in the row of its switch; empty = the default one. */
export function serverField<F extends SettingFields>(control: SettingSend<F>, field: keyof F & string, testId: string): SettingsRowField {
  return {
    label: t('pcLink.serverAddress'),
    help: t('pcLink.serverHelp'),
    error: valueProblem(control, field),
    testId,
    input: props => <SentField {...props} control={control} field={field} testId={testId} placeholder={t('pcLink.helperDefault')} />,
  }
}
