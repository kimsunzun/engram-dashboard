// One band of the notice layer (`NoticeOverlay`): tint, lines, severity icon, text, action, ✕. When a band shows, what it says and what closing
// remembers belong to the notice that draws it.
// ★Bands must be direct siblings in the layer's stack★ — each draws its bottom line and only the first a top line, so stacked bands share one.
// ADR-0542: every band is drawn here; a new one adds no classes or colours of its own. It covers the canvas, so its background stays opaque
//   (ADR-0276 · ADR-0277).

import { OctagonAlert, TriangleAlert, X } from 'lucide-react'
import type { ReactNode } from 'react'

interface Props {
  severity: 'danger' | 'warning'
  role: 'alert' | 'status'
  /** The band's own button; `busy` = its action runs, the button is off. */
  action?: { label: ReactNode; busy: boolean; onClick: () => void }
  /** Accessible name of ✕. */
  dismissLabel: string
  onDismiss: () => void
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

export default function NoticeBand({ severity, role, action, dismissLabel, onDismiss, children, ...data }: Props) {
  const { Icon, band, icon } = SEVERITY[severity]
  return (
    <div
      {...data}
      role={role}
      className={`flex shrink-0 items-start gap-3 border-b px-3 py-1 text-xs leading-5 text-foreground first:border-t ${band}`}
    >
      {/* `wrap-anywhere` = a requirement of the covering layer (the `NoticeOverlay` doc) — a text can carry a long path. */}
      <div className="flex min-w-0 items-start gap-2 wrap-anywhere">
        <Icon aria-hidden size={14} className={`my-1 shrink-0 ${icon}`} />
        <div className="min-w-0 py-px">{children}</div>
      </div>
      {action !== undefined && (
        <button
          type="button"
          className="h-5.5 shrink-0 rounded border border-[color:color-mix(in_srgb,var(--text)_35%,transparent)] px-2.5 leading-none enabled:hover:bg-[var(--tab-button-hover-bg)] disabled:cursor-default disabled:opacity-50"
          disabled={action.busy}
          aria-busy={action.busy}
          onClick={action.onClick}
        >
          {action.label}
        </button>
      )}
      <button
        type="button"
        aria-label={dismissLabel}
        className="ml-auto flex size-5.5 shrink-0 items-center justify-center rounded hover:bg-[var(--tab-button-hover-bg)]"
        onClick={onDismiss}
      >
        <X aria-hidden size={14} />
      </button>
    </div>
  )
}
