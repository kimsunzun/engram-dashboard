// The copy button of a code block — inside the block, at its top right corner, shown on hover and on focus (VS Code, Zed: ADR-0546), and while it says a copy failed.
// The shared button reads two contexts (`PressHoldContext`, `GroupOffContext`), and neither changes in a chat — there is one button per code block.
import { Check, Copy, TriangleAlert } from 'lucide-react'
import { useCallback } from 'react'

import { t } from '../../../i18n'
import { IconButton } from '../../ui/Button'
import { useCopyResult } from '../../ui/useCopyResult'

interface CopyButtonProps {
  /** Lazy computation — a code block's textContent is known only after render. */
  getText: () => string | null | undefined
  label?: string
}

export function CopyButton({ getText, label = t('common.copy') }: CopyButtonProps) {
  const { result, copy } = useCopyResult('chat/CopyButton')
  const copied = result === 'copied'
  const failed = result === 'failed'

  const onClick = useCallback(() => {
    const text = getText()
    if (text) copy(text)
  }, [getText, copy])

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
