// The on/off switch (ui-rules R33): it applies when pressed. Named by its row (`aria-labelledby`, `SettingsParts.tsx`) or by `aria-label`.

import { cn } from '../../lib/utils'
import { SoftDisabledButton, type SoftDisabledButtonProps } from './SoftDisabledButton'

export interface SwitchProps extends Omit<SoftDisabledButtonProps, 'onChange' | 'onClick' | 'children' | 'role' | 'aria-checked'> {
  checked: boolean
  onChange: (on: boolean) => void
  /** Its change is on its way. ★It can still be pressed★: whether a press then waits or is refused is the caller's (`disabled`). */
  busy?: boolean
}

export function Switch({ checked, onChange, busy, className, ...rest }: SwitchProps) {
  return (
    <SoftDisabledButton
      {...rest}
      role="switch"
      aria-checked={checked}
      aria-busy={busy || undefined}
      className={cn('ui-switch row-own-fill', className)}
      onClick={() => onChange(!checked)}
    />
  )
}
