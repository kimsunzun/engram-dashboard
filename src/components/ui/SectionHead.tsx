// The head of a part of a screen that opens in place — the library tree's head, the detail pane's toggles, an area of the agent presets: a chevron
//   and the part's name. A press anywhere on it opens or closes the part; the caller holds the open state. In a conversation: `DisclosureButton`.

import { ChevronDown, ChevronRight } from 'lucide-react'

import { cn } from '../../lib/utils'
import { SoftDisabledButton, type SoftDisabledButtonProps } from './SoftDisabledButton'

export interface SectionHeadProps extends SoftDisabledButtonProps {
  open: boolean
  /** Of the chevron, in px. */
  iconSize?: number
}

export function SectionHead({ open, iconSize = 16, className, children, ...rest }: SectionHeadProps) {
  const Chevron = open ? ChevronDown : ChevronRight
  return (
    <SoftDisabledButton
      {...rest}
      aria-expanded={open}
      className={cn(
        'flex h-8 min-w-0 items-center gap-1 rounded-[var(--radius-control)] px-1 text-left font-medium focus-visible:-outline-offset-2 not-aria-disabled:hover:bg-[var(--row-hover-bg)] aria-disabled:text-muted aria-disabled:[font-style:var(--row-dimmed-font-style)]',
        className,
      )}
    >
      <Chevron size={iconSize} aria-hidden="true" className="shrink-0" />
      <span className="truncate">{children}</span>
    </SoftDisabledButton>
  )
}
