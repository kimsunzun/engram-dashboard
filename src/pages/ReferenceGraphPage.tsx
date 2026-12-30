// The graph window, a kind of light window (`LightWindowPage.tsx`, which picks it and boots what it reads through): one reference graph, as in a
//   slot (`ReferenceGraphSlot.tsx`), under the viewer id the shell made for this window (`src-tauri/src/reference_graph_window.rs`).
// ADR-0591

import { useEffect, useRef, useState } from 'react'
import { invoke } from '@tauri-apps/api/core'

import LightWindowFrame from '../components/window/LightWindowFrame'
import { t } from '../i18n'
import { useLanguage } from '../i18n/react'
import ReferenceGraphSlot from '../slots/reference-graph/ReferenceGraphSlot'
import { reportFirstPaint } from '../theme/firstPaint'
import type { LightWindowKindProps } from './LightWindowPage'

export default function ReferenceGraphPage({ attached }: LightWindowKindProps) {
  useLanguage()
  const rootRef = useRef<HTMLDivElement>(null)
  const [viewerId, setViewerId] = useState<string | null>(null)
  const [failed, setFailed] = useState(false)
  // The title is something to show.
  useEffect(() => reportFirstPaint(null), [])
  useEffect(() => {
    let disposed = false
    invoke<string>('reference_graph_window_viewer').then(
      id => {
        if (!disposed) setViewerId(id)
      },
      (e: unknown) => {
        console.warn('[referenceGraph] reading the viewer id failed:', e)
        if (!disposed) setFailed(true)
      },
    )
    return () => {
      disposed = true
    }
  }, [])
  return (
    <LightWindowFrame title={t('referenceGraph.title')} contentRef={rootRef}>
      {failed && (
        <div role="alert" className="p-[12px]">
          {t('lightWindow.readFailed')}
        </div>
      )}
      {attached && viewerId !== null && (
        <div style={{ flex: 1, minHeight: 0 }}>
          <ReferenceGraphSlot viewerId={viewerId} />
        </div>
      )}
    </LightWindowFrame>
  )
}
