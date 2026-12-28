// The empty screen of a phone that no PC was added to, in place of an empty slot's "+" or an agent slot's "Connecting…".

import { useLayoutEffect } from 'react'

import { Button } from '../../../components/ui/Button'
import { useTabShown } from '../../../components/ui/tabShown'
import { t } from '../../../i18n'
import { usePhoneLinkStore } from '../../../store/phoneLinkStore'

/** While `says` in a tab in sight, the band does not say "No PC added yet" too — it would cover the [Add PC] that stands there. */
export function useSaysNoPc(says: boolean): void {
  const shown = useTabShown() && says
  // Before paint, so the band does not show for a frame.
  useLayoutEffect(() => {
    if (!shown) return
    usePhoneLinkStore.setState(s => ({ saying: s.saying + 1 }))
    return () => usePhoneLinkStore.setState(s => ({ saying: s.saying - 1 }))
  }, [shown])
}

export function NoPcAdded() {
  useSaysNoPc(true)
  return (
    <div data-testid="no-pc-added" className="flex flex-col items-center gap-3">
      <span className="engram-status-text">{t('phone.noPcAdded')}</span>
      <Button kind="main" testId="no-pc-add" onClick={() => usePhoneLinkStore.getState().openDialog('add')}>
        {t('pcLink.addPc')}
      </Button>
    </div>
  )
}
