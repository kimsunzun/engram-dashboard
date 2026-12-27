// The head of a part of the library screen that opens in place — the tree's head, the detail pane's toggles: a chevron and the part's name.

import { ChevronDown, ChevronRight } from 'lucide-react'

import { SoftDisabledButton, type SoftDisabledButtonProps } from '../../components/ui/SoftDisabledButton'
import { cn } from '../../lib/utils'

export function SectionHead({ open, className, children, ...rest }: SoftDisabledButtonProps & { open: boolean }) {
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
      <Chevron size={16} aria-hidden="true" className="shrink-0" />
      <span className="truncate">{children}</span>
    </SoftDisabledButton>
  )
}
