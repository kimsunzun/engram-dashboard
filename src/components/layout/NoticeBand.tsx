// One band of the notice layer (`NoticeOverlay`): tint, lines, severity icon, text, action, ✕. When a band shows, what it says and what closing
// remembers belong to the notice that draws it.
// ★Bands must be direct siblings in the layer's stack★ — each draws its bottom line and only the first a top line, so stacked bands share one.
// ADR-0542: every band is drawn here; a new one adds no classes or colours of its own. It covers the canvas, so its background stays opaque
//   (ADR-0276 · ADR-0277).

import { OctagonAlert, TriangleAlert, X } from 'lucide-react'
import { useRef, type ReactNode } from 'react'

import { Button, IconButton } from '../ui/Button'
import { useModalOpen } from '../ui/modalStack'
import { useSelfHide } from '../ui/useSelfHide'

interface Props {
  severity: 'danger' | 'warning'
  role: 'alert' | 'status'
  /** The band's own button; `busy` = its action runs, the button is off — the waiting label is the caller's (`WaitLabel`). */
  action?: { label: ReactNode; busy: boolean; onClick: () => void }
  /** Accessible name of ✕. */
  dismissLabel: string
  /** On ✕, and once `hideAfter` is over. */
  onDismiss: () => void
  /** It goes by itself after this many ms, held as `useSelfHide` says and under an open dialog. A band without it stays. */
  // ADR-0598
  hideAfter?: number
  children: ReactNode
  [data: `data-${string}`]: string | undefined
}

// e-ink has one colour for both severities — the icon's shape tells them apart.
const SEVERITY = {
  danger: {
    Icon: OctagonAlert,
    band: 'border-[color:var(--band-danger-border)] bg-[var(--band-danger-bg)]',
    icon: 'text-[color:var(--status-danger)]',
  },
  warning: {
    Icon: TriangleAlert,
    band: 'border-[color:var(--band-warning-border)] bg-[var(--band-warning-bg)]',
    icon: 'text-[color:var(--status-blocked)]',
  },
} as const

export default function NoticeBand({ severity, role, action, dismissLabel, onDismiss, hideAfter, children, ...data }: Props) {
  const root = useRef<HTMLDivElement>(null)
  const holds = useSelfHide(root, { after: hideAfter, held: useModalOpen(), hide: onDismiss })
  const { Icon, band, icon } = SEVERITY[severity]
  return (
    <div
      ref={root}
      {...data}
      {...holds}
      data-notice-band=""
      role={role}
      className={`flex shrink-0 items-start gap-3 border-b px-3 py-1.5 text-[13px] leading-5 text-foreground first:border-t ${band}`}
    >
      {/* `wrap-anywhere` = a requirement of the covering layer (the `NoticeOverlay` doc) — a text can carry a long path. */}
      <div className="flex min-w-0 items-start gap-2 wrap-anywhere">
        <Icon aria-hidden size={14} className={`my-[5px] shrink-0 ${icon}`} />
        <div className="min-w-0 py-0.5">{children}</div>
      </div>
      {action !== undefined && (
        <Button small className="shrink-0" disabled={action.busy} aria-busy={action.busy || undefined} onClick={action.onClick}>
          {action.label}
        </Button>
      )}
      <IconButton small label={dismissLabel} className="ml-auto shrink-0" onClick={onDismiss}>
        <X aria-hidden />
      </IconButton>
    </div>
  )
}
