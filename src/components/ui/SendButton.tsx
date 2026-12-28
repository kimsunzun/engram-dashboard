// The button of a wait whose outcome the screen shows itself: the caller runs its lock group and passes it here. `WaitButton` (`daemonWait.tsx`) runs the
//   action by itself and hands the outcome on.

import type { ReactNode } from 'react'

import { Button, type ButtonProps } from './Button'
import type { DaemonWait } from './daemonWait'

/**
 * A button whose press waits for the daemon: off with its whole lock group (`wait`), and once its own run (`tag`) shows, `busyLabel`
 * with a spinner.
 */
export function SendButton({
  wait,
  tag,
  label,
  busyLabel,
  disabled,
  ...button
}: Omit<ButtonProps, 'busy' | 'children'> & { wait: DaemonWait; tag: string; label: ReactNode; busyLabel: ReactNode }) {
  const mine = wait.waiting && wait.tag === tag
  const busy = mine && wait.showing
  return (
    <Button {...button} disabled={disabled || wait.waiting} busy={busy} aria-busy={mine || undefined}>
      {busy ? busyLabel : label}
    </Button>
  )
}
