// ui-rules R41 (ADR-0546): the settings button (⚙) — at the right end of the title row, in a cell as wide as a one-digit window number and on the line
//   of the number and the window buttons. It runs the registry command `settings.open` (ADR-0462), the same one the LLM runs.
// ★No `MODAL_LIVE`★ (ADR-0540, R15): it takes no press under a modal. It is outside the tab bar, so its key is read from the `global` rows alone.

import { useRef, type CSSProperties } from 'react'
import { Settings } from 'lucide-react'

import type { KeybindingsClient } from '../../../api/keybindingsClient'
import { fireAndForget } from '../../../commands/dispatch'
import { t } from '../../../i18n'
import { useKeyLabels, usePlaceChain, withKey } from '../../../keymap/labels'
import { IconButton } from '../../ui/Button'
import { SETTINGS_W } from './metrics'

/** `keybindings` = the keybindings whose key the tooltip shows; a test plugs in a fake (ADR-0012), production uses the window's client. */
export default function SettingsButton({ keybindings }: { keybindings?: KeybindingsClient }) {
  const ref = useRef<HTMLButtonElement>(null)
  const chain = usePlaceChain(ref)
  const labels = useKeyLabels(keybindings)
  return (
    <div style={CELL}>
      <IconButton
        ref={ref}
        small
        label={t('settings.open')}
        title={withKey(t('settings.open'), labels('settings.open', chain))}
        testId="tab-settings"
        className={LOOK}
        onClick={() => fireAndForget('settings.open')}
      >
        <Settings aria-hidden strokeWidth={1.5} />
      </IconButton>
    </div>
  )
}

// The colours and glyph size of the window buttons beside it (`CaptionButtons`), which dim with an inactive window.
const LOOK = 'text-[color:var(--caption-fg)] hover:bg-[var(--caption-hover-bg)] hover:text-[color:var(--text)] [&>svg]:size-3.5'

const CELL: CSSProperties = {
  flex: `0 0 ${SETTINGS_W}px`,
  alignSelf: 'stretch',
  boxSizing: 'border-box',
  borderBottom: '1px solid var(--tab-bar-edge)',
  display: 'flex',
  alignItems: 'center',
  justifyContent: 'center',
}
