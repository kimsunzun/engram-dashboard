// Reasoning (thinking) row — Claude Code VSCode extension look (our own implementation).
//
// ★Empty content case (load-bearing)★: the opus family emits encrypted thinking — only a signature comes and there is no plain-text
//   reasoning text (the basis section of ADR-0049). Even then the existence of thinking "having happened" must show, so the collapsed label is
//   drawn but, with nothing to expand, kept non-interactive.
import { useState } from 'react'

import { DisclosureButton } from '@/components/ui/DisclosureButton'
import { isPhone } from '@/device/phone'
import { cn } from '@/lib/utils'
import { ScrollArea } from '@/components/ui/scroll-area'
import { t } from '../../../i18n'

interface ThoughtRowProps {
  content?: string
  streaming?: boolean
  label?: string
}

export function ThoughtRow({ content, streaming = false, label = t('chat.thought') }: ThoughtRowProps) {
  const [expanded, setExpanded] = useState(false)
  const hasContent = !!content && content.trim().length > 0
  const interactive = hasContent

  return (
    <div>
      <DisclosureButton
        open={interactive ? expanded : null}
        onClick={() => setExpanded((o) => !o)}
        title={interactive ? undefined : t('common.contentPrivate')}
      >
        <span className={cn(streaming && 'animate-pulse')}>{label}</span>
      </DisclosureButton>

      {interactive && expanded && (
        // ★max-h goes on the Viewport (the real scroll node), not the Root★: the Radix Viewport has overflowY:scroll
        //   inline but without a height cap it stretches to the content height and the scroll range becomes 0 — if max-h is put only on the Root,
        //   the Viewport (height:100%) resolves to auto against an *indefinite* parent (Root = max-height only) and
        //   still grows to the content height, and the Root's overflow-hidden cuts at 200px so scrolling cannot reach it (regression).
        //   Only with max-height directly on the Viewport does it mesh with overflowY:scroll and become a real scroll container
        //   (~100 lines of reasoning → box stays ≤200px + the last line is reachable by wheel·drag scroll). border/padding is a visual
        //   frame so it goes on the Root.
        <ScrollArea
          className="mt-1 border-l border-border pl-3"
          viewportClassName="max-h-[200px]"
          barInView
        >
          {/* ADR-0602: the bar that stays in view floats over the right end of the lines; on a phone it comes only while scrolling. `contain-inline-size`:
              Radix's `display: table` wrapper would grow to a word wider than the box, and the padding would lie outside it with the end of the word. */}
          <div className={cn('contain-inline-size text-[0.923em] text-muted whitespace-pre-wrap break-words', !isPhone() && 'pr-[var(--scrollbar-size)]')}>{content}</div>
        </ScrollArea>
      )}
    </div>
  )
}

export default ThoughtRow
