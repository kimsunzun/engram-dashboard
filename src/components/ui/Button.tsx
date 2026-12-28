// The buttons of the app (ui-rules R34): two kinds of button, the icon button and the button that looks like a link. A screen draws none of its own.
// The look is in `uiParts.css`; on a raised surface (dialog, popup) a button takes the raised fill by CSS, not by a prop.

import type { ReactNode } from 'react'

import { cn } from '../../lib/utils'
import { SoftDisabledButton, type SoftDisabledButtonProps } from './SoftDisabledButton'
import { Spinner } from './Spinner'

export interface ButtonProps extends SoftDisabledButtonProps {
  /** `main` = filled, at most one per dialog or row. */
  kind?: 'ordinary' | 'main'
  /** It removes something: red text, or a red fill on the main button. */
  danger?: boolean
  /** 24 px high, for tight editor heads. */
  small?: boolean
  /** Its action is running: it cannot be pressed and shows a spinner before the label. The label is the caller's ("Saving…"). */
  busy?: boolean
}

export function Button({ kind = 'ordinary', danger, small, busy, disabled, className, children, ...rest }: ButtonProps) {
  return (
    <SoftDisabledButton
      {...rest}
      disabled={disabled || busy}
      aria-busy={busy || rest['aria-busy'] || undefined}
      data-kind={kind}
      data-danger={danger ? '' : undefined}
      data-small={small ? '' : undefined}
      className={cn('ui-button row-own-fill', className)}
    >
      {busy && <Spinner size={20} />}
      {children}
    </SoftDisabledButton>
  )
}

export interface IconButtonProps extends Omit<SoftDisabledButtonProps, 'aria-label'> {
  /** Its name, and its tooltip unless `title` says more. */
  label: string
  /** 24 px instead of 32. */
  small?: boolean
  danger?: boolean
  /** The icon. */
  children: ReactNode
}

export function IconButton({ label, title = label, small, danger, className, ...rest }: IconButtonProps) {
  return (
    <SoftDisabledButton
      {...rest}
      aria-label={label}
      title={title}
      data-small={small ? '' : undefined}
      data-danger={danger ? '' : undefined}
      className={cn('ui-icon-button', className)}
    />
  )
}

export interface TextLinkProps extends SoftDisabledButtonProps {
  danger?: boolean
  /** As [`ButtonProps.busy`]. */
  busy?: boolean
}

/** An action drawn as a link — for the quiet answer beside the buttons ("Don't save"). It is a button to a screen reader. */
export function TextLink({ danger, busy, disabled, className, children, ...rest }: TextLinkProps) {
  return (
    <SoftDisabledButton
      {...rest}
      disabled={disabled || busy}
      aria-busy={busy || rest['aria-busy'] || undefined}
      data-danger={danger ? '' : undefined}
      className={cn('ui-text-link', className)}
    >
      {busy && <Spinner />}
      {children}
    </SoftDisabledButton>
  )
}
