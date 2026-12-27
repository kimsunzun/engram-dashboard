// The head of something that opens in place — a tool call, a run of tool calls, a thought: a chevron and one quiet line that brightens on
//   hover (VS Code's chat: `chatThinkingContent.css`, the collapsed label of `chat.css`). The caller holds the open state and draws what opens.
// ★It reads no context and holds no state★, unlike the other parts (`SoftDisabledButton`): a conversation draws hundreds of them. In a dialog
//   that can hold presses the caller passes `held`.

import { ChevronDown, ChevronRight } from 'lucide-react'
import type { ComponentPropsWithoutRef } from 'react'

import { cn } from '../../lib/utils'
import { DIMMED } from './dimmed'

export interface DisclosureButtonProps extends Omit<ComponentPropsWithoutRef<'button'>, 'aria-expanded'> {
  /** `null` = there is nothing to open: no chevron, and a press does nothing. */
  open: boolean | null
  /** The dialog around it refuses presses for now (`PressHoldContext`, read by the caller): it looks and reads unavailable, and keeps the focus. */
  held?: boolean
}

// The negative margins take back the padding, so the line stands where bare text would (the chat's rail dots are set by the text).
const LINE =
  '-my-0.5 -ml-0.5 flex w-full items-center gap-1.5 rounded-[4px] py-0.5 pr-1.5 pl-0.5 text-left text-[0.923em] text-muted select-none focus-visible:outline focus-visible:outline-1 focus-visible:outline-accent'
// e-ink: the text is black at rest too, so the outline is the whole hover there (`none` in the other themes).
const HOVER = 'cursor-pointer hover:text-foreground hover:[outline:var(--row-hover-outline)]'

export function DisclosureButton({ open, held = false, disabled, className, style, onClick, children, ...rest }: DisclosureButtonProps) {
  const Chevron = open ? ChevronDown : ChevronRight
  const pressable = open !== null && !disabled && !held
  return (
    <button
      {...rest}
      type="button"
      disabled={disabled}
      aria-disabled={held || undefined}
      aria-expanded={open ?? undefined}
      onClick={pressable ? onClick : undefined}
      className={cn(LINE, pressable ? HOVER : 'cursor-default', className)}
      style={held ? { ...DIMMED, ...style } : style}
    >
      {open !== null && <Chevron aria-hidden className="size-3 flex-none" />}
      {children}
    </button>
  )
}
