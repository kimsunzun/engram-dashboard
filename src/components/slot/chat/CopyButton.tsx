// The copy button of a code block — inside the block, at its top right corner, shown on hover and on focus (VS Code, Zed: ADR-0546), and while it says a copy failed.
// The shared button reads one context (`PressHoldContext`), which never changes outside a dialog — there is one button per code block.
import { Check, Copy, TriangleAlert } from 'lucide-react'
import { useCallback, useEffect, useState } from 'react'

import { t } from '../../../i18n'
import { copyText } from '../../../lib/copyText'
import { IconButton } from '../../ui/Button'

/** How long the button says what a copy came to. */
const RESULT_MS = 1500

interface CopyButtonProps {
  /** Lazy computation — a code block's textContent is known only after render. */
  getText: () => string | null | undefined
  label?: string
}

export function CopyButton({ getText, label = t('common.copy') }: CopyButtonProps) {
  // An object per press, so that a second press shows its result for the whole time.
  const [result, setResult] = useState<{ ok: boolean } | null>(null)
  const copied = result?.ok === true
  const failed = result?.ok === false

  useEffect(() => {
    if (result === null) return
    const timer = setTimeout(() => setResult(null), RESULT_MS)
    return () => clearTimeout(timer)
  }, [result])

  const onClick = useCallback(() => {
    const text = getText()
    if (!text) return
    void copyText(text, 'chat/CopyButton').then((ok) => setResult({ ok }))
  }, [getText])

  return (
    // Its own opaque fill: it lies over the end of a long first line.
    <IconButton
      small
      label={copied ? t('common.copied') : failed ? t('common.copyFailed') : label}
      danger={failed}
      onClick={onClick}
      className={`absolute top-1.5 right-1.5 border-button-border-raised bg-elevated ${failed ? 'opacity-100' : 'opacity-0'} transition-opacity group-hover:opacity-100 [@media(hover:none)]:opacity-100 hover:bg-button-raised focus-visible:opacity-100`}
    >
      {copied ? <Check aria-hidden /> : failed ? <TriangleAlert aria-hidden /> : <Copy aria-hidden />}
    </IconButton>
  )
}
