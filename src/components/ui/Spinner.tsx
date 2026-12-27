// The turning ring of something that is working — in a button, beside a control. It always turns, on e-ink too (ADR-0226, `loading-panel.css`).

import { LoaderCircle } from 'lucide-react'

import './loading-panel.css'

/** Hidden from screen readers: the control it sits in or beside says it is busy. `size` in px. */
export function Spinner({ size = 16 }: { size?: number }) {
  return <LoaderCircle aria-hidden size={size} className="engram-loading-spinner shrink-0" />
}
