import type { CSSProperties } from 'react'

/** The look of what is there but does not count now (an unavailable row, stale data): dimmed; e-ink has no dimming and says it in italics. */
export const DIMMED: CSSProperties = { opacity: 'var(--row-dimmed-opacity)', fontStyle: 'var(--row-dimmed-font-style)' }
