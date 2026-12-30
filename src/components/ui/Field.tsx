// The fields of the app (ui-rules R26, R37): text field, text area, search field, the button that opens a popup list, the checkbox, and a value that
//   only shows. A screen draws no input of its own. There is no native select: `SelectButton` is only the look, its list is the caller's popup.
// ★Only fields have the 3:1 border★ (R34), and a field is filled with the page's colour on every surface.
// ★An unavailable field is `aria-disabled` and read-only, not `disabled`★ — it keeps the focus and its text can still be copied. A field that only
//   waits for an answer takes `readOnly` and keeps its look.
// ★In a settings group that is off★ (`groupOff.ts`) a field is unavailable whatever its caller says, and its caller hears neither its keys nor that it was left: Enter
//   and leaving send the value (ui-rules R33). What has to land first keeps its group on, or stands in `StaysOn`.
// With a `testId`, the help and error lines carry it with `-help` / `-error` added.

import { useContext, useId, useRef, type ComponentPropsWithoutRef, type ReactNode, type Ref, type SyntheticEvent } from 'react'
import { ChevronDown, OctagonAlert, Search, X } from 'lucide-react'

import { t } from '../../i18n'
import { cn } from '../../lib/utils'
import { IconButton } from './Button'
import { FieldErrorBox } from './FieldErrorBox'
import type { Rect } from './floatingPlacement'
import { GroupOffContext } from './groupOff'
import { hasContent } from './hasContent'
import { PressHoldContext } from './pressHold'
import { SoftDisabledButton, type SoftDisabledButtonProps } from './SoftDisabledButton'
import './uiParts.css'

/** Over the caller's own handlers in a group that is off (head). */
const UNHEARD = { onKeyDown: undefined, onBlur: undefined }

interface FieldText {
  /** The visible label above the field. Without one the caller names the field (`aria-label`, `aria-labelledby`). */
  label?: ReactNode
  /** One line on what the value is for, or why the field is unavailable. */
  help?: ReactNode
  /** What is wrong with the value; set = the field is invalid. */
  error?: ReactNode
  /** The value is wrong and the caller says why elsewhere (`SettingsField`'s `error`). */
  invalid?: boolean
  /** The error is a box over what is below the field, for a field with no room under it; answers where the field can be seen, in window coordinates. */
  errorOver?: () => Rect
  /** Monospace, for an ID. */
  mono?: boolean
  /** Unavailable (head). */
  disabled?: boolean
  /** Of the whole field; default = the room it is in (200 px as a settings row's control). */
  width?: number | string
  testId?: string
}

/**
 * The line that says what is wrong, under a field or beside what was refused. The danger icon of the notice bands (ui-rules R14) tells it
 * without colour, which e-ink does not have.
 */
export function FieldError({ className, children, ...rest }: ComponentPropsWithoutRef<'div'>) {
  return (
    <div {...rest} className={cn('ui-field-error', className)}>
      <OctagonAlert aria-hidden />
      {children}
    </div>
  )
}

/** The label, help and error around a field, tied to it by id. */
function useFieldFrame({ label, help, error, errorOver, width, testId }: FieldText, own: { id?: string; describedBy?: string }) {
  const base = useId()
  const id = own.id ?? base
  const helpId = `${base}-help`
  const errorId = `${base}-error`
  const describedBy = [own.describedBy, hasContent(error) && errorId, hasContent(help) && helpId].filter(Boolean).join(' ') || undefined
  const refusal = hasContent(error) && (
    <FieldError role="alert" id={errorId} data-testid={testId && `${testId}-error`}>
      {error}
    </FieldError>
  )
  const frame = (field: ReactNode) => (
    <div className="ui-field" data-labelled={hasContent(label) ? '' : undefined} style={width === undefined ? undefined : { width }}>
      {hasContent(label) && (
        <label className="ui-field-label" htmlFor={id}>
          {label}
        </label>
      )}
      {field}
      {refusal && errorOver !== undefined ? (
        <FieldErrorBox field={() => document.getElementById(id)} seenIn={errorOver}>
          {refusal}
        </FieldErrorBox>
      ) : (
        refusal
      )}
      {hasContent(help) && (
        <div id={helpId} className="ui-field-help" data-testid={testId && `${testId}-help`}>
          {help}
        </div>
      )}
    </div>
  )
  return { id, describedBy, frame }
}

export interface TextFieldProps extends FieldText, Omit<ComponentPropsWithoutRef<'input'>, keyof FieldText | 'aria-disabled' | 'aria-invalid'> {
  ref?: Ref<HTMLInputElement>
}

export function TextField({ label, help, error, invalid, errorOver, mono, disabled, width, testId, className, readOnly, ...rest }: TextFieldProps) {
  const groupOff = useContext(GroupOffContext)
  const off = groupOff || disabled
  const { id, describedBy, frame } = useFieldFrame({ label, help, error, errorOver, width, testId }, { id: rest.id, describedBy: rest['aria-describedby'] })
  return frame(
    <input
      type="text"
      {...rest}
      {...(groupOff && UNHEARD)}
      id={id}
      aria-describedby={describedBy}
      aria-invalid={invalid || hasContent(error) || undefined}
      aria-disabled={off || undefined}
      readOnly={off || readOnly}
      data-mono={mono ? '' : undefined}
      data-testid={testId}
      className={cn('ui-input row-own-fill', className)}
    />,
  )
}

export interface TextAreaProps extends FieldText, Omit<ComponentPropsWithoutRef<'textarea'>, keyof FieldText | 'aria-disabled' | 'aria-invalid'> {
  ref?: Ref<HTMLTextAreaElement>
}

export function TextArea({ label, help, error, invalid, errorOver, mono, disabled, width, testId, className, readOnly, ...rest }: TextAreaProps) {
  const groupOff = useContext(GroupOffContext)
  const off = groupOff || disabled
  const { id, describedBy, frame } = useFieldFrame({ label, help, error, errorOver, width, testId }, { id: rest.id, describedBy: rest['aria-describedby'] })
  return frame(
    <textarea
      rows={2}
      {...rest}
      {...(groupOff && UNHEARD)}
      id={id}
      aria-describedby={describedBy}
      aria-invalid={invalid || hasContent(error) || undefined}
      aria-disabled={off || undefined}
      readOnly={off || readOnly}
      data-mono={mono ? '' : undefined}
      data-testid={testId}
      className={cn('ui-input row-own-fill', className)}
    />,
  )
}

export interface ReadOnlyValueProps {
  label: string
  testId: string
  children: ReactNode
}

/** What a dialog shows and lets no one change — an ID, how a link runs — under a label like a field's. */
export function ReadOnlyValue({ label, testId, children }: ReadOnlyValueProps) {
  return (
    <div className="ui-field" data-labelled="">
      <div className="ui-field-label">{label}</div>
      <div className="ui-dialog-block" data-testid={testId}>
        {children}
      </div>
    </div>
  )
}

export interface SearchFieldProps extends Omit<ComponentPropsWithoutRef<'input'>, 'value' | 'onChange' | 'type' | 'aria-label' | 'aria-disabled'> {
  /** What is searched — its name and, unless given, its placeholder ("Search skills"). */
  label: string
  value: string
  /** Typing, and the clear button with `''`. */
  onChange: (value: string) => void
  /** Unavailable (head). Then, and with `readOnly`, there is no clear button. */
  disabled?: boolean
  /** 28 px high instead of 36, for a popup or a tight head. */
  small?: boolean
  testId?: string
  ref?: Ref<HTMLInputElement>
}

export function SearchField({ label, value, onChange, disabled, readOnly, small, testId, className, placeholder = label, ref, ...rest }: SearchFieldProps) {
  const input = useRef<HTMLInputElement | null>(null)
  const groupOff = useContext(GroupOffContext)
  const off = groupOff || disabled
  return (
    <div className="ui-search" data-small={small ? '' : undefined}>
      <Search aria-hidden />
      <input
        {...rest}
        {...(groupOff && UNHEARD)}
        ref={el => {
          input.current = el
          if (typeof ref === 'function') return ref(el)
          if (ref) ref.current = el
        }}
        type="search"
        aria-label={label}
        aria-disabled={off || undefined}
        readOnly={off || readOnly}
        placeholder={placeholder}
        value={value}
        data-testid={testId}
        className={cn('ui-input row-own-fill', className)}
        onChange={e => onChange(e.target.value)}
      />
      {value !== '' && !off && !readOnly && (
        <IconButton
          small
          label={t('ui.clearSearch')}
          testId={testId && `${testId}-clear`}
          onClick={() => {
            onChange('')
            // The button goes with the text; without this the focus would fall to the body.
            input.current?.focus()
          }}
        >
          <X aria-hidden />
        </IconButton>
      )}
    </div>
  )
}

export interface SelectButtonProps extends SoftDisabledButtonProps {
  /** Its list is open. */
  open: boolean
  /** The value shown, cut with an ellipsis when it does not fit. */
  children: ReactNode
}

/** `aria-labelledby` names what is chosen (a row's name); the value is read after it. */
export function SelectButton({ open, className, children, 'aria-labelledby': labelledBy, ...rest }: SelectButtonProps) {
  const ownId = useId()
  const id = rest.id ?? ownId
  return (
    <SoftDisabledButton
      aria-haspopup="listbox"
      {...rest}
      id={id}
      aria-expanded={open}
      aria-labelledby={labelledBy && `${labelledBy} ${id}`}
      className={cn('ui-input ui-select row-own-fill', className)}
    >
      <span>{children}</span>
      <ChevronDown aria-hidden />
    </SoftDisabledButton>
  )
}

export interface CheckboxProps
  extends Omit<ComponentPropsWithoutRef<'input'>, 'type' | 'checked' | 'onChange' | 'disabled' | 'readOnly' | 'aria-disabled'> {
  checked: boolean
  onChange: (checked: boolean) => void
  /** Fixed for now: it keeps the focus and a press changes nothing, here or in the row around it. */
  disabled?: boolean
  testId?: string
  ref?: Ref<HTMLInputElement>
  /** The label, to the right of the box. */
  children?: ReactNode
}

const stop = (e: SyntheticEvent) => e.stopPropagation()

export function Checkbox({ checked, onChange, disabled: ownDisabled, testId, className, children, ...rest }: CheckboxProps) {
  const disabled = useContext(GroupOffContext) || ownDisabled
  // The look only, as in `SoftDisabledButton`: the dialog refuses the press.
  const looksOff = useContext(PressHoldContext) || disabled
  return (
    <label
      className={cn('ui-checkbox', className)}
      data-disabled={looksOff ? '' : undefined}
      onClick={disabled ? stop : undefined}
      onDoubleClick={disabled ? stop : undefined}
    >
      <input
        {...rest}
        type="checkbox"
        className="row-own-fill"
        checked={checked}
        aria-disabled={looksOff || undefined}
        data-testid={testId}
        onChange={e => {
          if (!disabled) onChange(e.target.checked)
        }}
      />
      {children}
    </label>
  )
}
