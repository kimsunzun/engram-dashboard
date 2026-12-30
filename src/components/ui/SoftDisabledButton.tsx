// The one raw `<button>` under every pressable shared part.
// ★Unavailable = `aria-disabled`, not `disabled`★: a focused button that becomes `disabled` drops the focus to the body, out of its dialog, and
//   shows no tooltip — so a reason can be given as `title` or `aria-describedby`. The press is refused here.
// ★In a settings group that is off★ (`groupOff.ts`) it is unavailable too, whatever its caller says.
// ★While the dialog around it holds presses★ (`pressHold.ts`, ui-rules R24) it looks and reads unavailable; the dialog refuses the press, not this button.

import { useContext, type ButtonHTMLAttributes, type Ref } from 'react'

import { cn } from '../../lib/utils'
import { GroupOffContext } from './groupOff'
import { PressHoldContext } from './pressHold'
import './uiParts.css'

export interface SoftDisabledButtonProps extends Omit<ButtonHTMLAttributes<HTMLButtonElement>, 'aria-disabled'> {
  /** Unavailable: it keeps the focus and its tooltip, and a press does nothing — neither here nor in the row around it, as with a native disabled button. */
  disabled?: boolean
  testId?: string
  ref?: Ref<HTMLButtonElement>
}

export function SoftDisabledButton({ disabled: ownDisabled = false, testId, type = 'button', className, onClick, onDoubleClick, ...rest }: SoftDisabledButtonProps) {
  const disabled = useContext(GroupOffContext) || ownDisabled
  const held = useContext(PressHoldContext)
  return (
    <button
      {...rest}
      type={type}
      aria-disabled={disabled || held || undefined}
      data-held={held && !disabled ? '' : undefined}
      data-testid={testId}
      className={cn('ui-press', className)}
      onClick={e => {
        if (!disabled) return onClick?.(e)
        // Prevented too: a submit button would send its form.
        e.preventDefault()
        e.stopPropagation()
      }}
      onDoubleClick={e => {
        if (disabled) e.stopPropagation()
        else onDoubleClick?.(e)
      }}
    />
  )
}
