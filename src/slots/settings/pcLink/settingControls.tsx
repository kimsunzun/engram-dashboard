// A switch and a typed field of the connection pages, each over its own `SettingSend` (ADR-0548).

import type { ReactNode } from 'react'

import { TextField } from '../../../components/ui/Field'
import { SettingsField } from '../../../components/ui/SettingsParts'
import { Spinner } from '../../../components/ui/Spinner'
import { Switch } from '../../../components/ui/Switch'
import { t } from '../../../i18n'
import type { SettingFields } from '../settingSender'
import type { SettingSend } from '../useSettingSend'
import { ProblemText, refusedName, refusedValue } from './peerUi'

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

/**
 * A typed setting: Enter or leaving it sends it (ADR-0548); its problem shows under it until it is typed in again — but what the value has to be
 * ([`refusedValue`]) stands in place of the help line of the `SettingsField` around it.
 */
export function SentField<F extends SettingFields>({
  control,
  field,
  error,
  noAnswer,
  ...rest
}: {
  control: SettingSend<F>
  field: keyof F & string
  /** What the page itself finds wrong with the text. */
  error?: ReactNode
  noAnswer: 'pcLink.noAnswerName' | 'pcLink.noAnswerMethods'
  testId: string
  id?: string
  width?: number
  placeholder?: string
  inputMode?: 'numeric'
  'aria-labelledby'?: string
  'aria-describedby'?: string
}) {
  const problem = control.problem?.fields.includes(field) ? control.problem : null
  const text = String(control.shown(field) ?? '')
  // This PC's name has no help line of its own to give way.
  const name = field === 'lan_name' ? refusedName(problem, field, text.trim()) : null
  const inHelp = name === null && refusedValue(problem, field) !== null
  return (
    <TextField
      {...rest}
      spellCheck={false}
      value={text}
      invalid={inHelp}
      error={error ?? name ?? (problem && !inHelp && <ProblemText problem={problem} noAnswer={noAnswer} />)}
      onChange={e => control.type(field, e.target.value)}
      onBlur={() => control.commit()}
      onKeyDown={e => {
        // An Enter that confirms IME composition (isComposing, keyCode 229 in WebView2) is not a commit — as `RichSlot`'s input.
        if (e.key === 'Enter' && !(e.nativeEvent.isComposing || e.keyCode === 229)) control.commit()
      }}
    />
  )
}

/** The address of a relay or lookup server; empty = the default one. */
export function ServerField<F extends SettingFields>({ control, field, testId }: { control: SettingSend<F>; field: keyof F & string; testId: string }) {
  return (
    <SettingsField label={t('pcLink.serverAddress')} help={t('pcLink.serverHelp')} error={refusedValue(control.problem, field)} testId={testId}>
      {({ id, helpId }) => (
        <SentField
          control={control}
          field={field}
          testId={testId}
          noAnswer="pcLink.noAnswerMethods"
          id={id}
          aria-describedby={helpId}
          width={290}
          placeholder={t('pcLink.helperDefault')}
        />
      )}
    </SettingsField>
  )
}
