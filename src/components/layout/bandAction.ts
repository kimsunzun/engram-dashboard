// The one button that goes with what the connection says, and its press — the band's, and on a phone also the one in the PC's row in the settings, so that a
//   closed band takes no way on with it. ADR-0554

import { useState } from 'react'

import { getDaemonControl } from '../../api/clientFactory'
import type { BandView } from '../../api/connectionBand'
import { runAsHuman } from '../../commands/registry'
import { t } from '../../i18n'
import { usePhoneLinkStore } from '../../store/phoneLinkStore'

export interface BandAction {
  /** For the log. */
  name: 'reconnect' | 'add PC' | 'ask again' | 'cancel'
  label: string
  busyLabel: string
  run: () => unknown
  /** Nothing else tells that the press was refused: the shell of a phone says nothing more of a change it could not save, while a new try answers with the band. */
  tellsRefusal?: boolean
}

/** On a phone: asks the PC now, in the states where no try comes by itself while the app stays in front, or the tries so far reached nothing; else `null`. */
export function askNowAction(view: BandView): BandAction | null {
  const again: BandAction = { name: 'reconnect', label: t('pcLink.tryAgain'), busyLabel: t('pcLink.retrying'), run: () => getDaemonControl().start() }
  switch (view.kind) {
    case 'unreachable':
    case 'link_failed':
      return again
    case 'other_version':
      // A new try helps once the PC was updated; the update of this app starts it anew.
      return view.older === 'app' ? null : again
    case 'not_added':
      // Asking a PC that took this phone off its list is a step of its own: a plain new try would only hear the same answer.
      return view.removed
        ? { name: 'ask again', label: t('phone.askAgain'), busyLabel: t('phone.askAgain'), run: () => runAsHuman('phoneLink.askAgain'), tellsRefusal: true }
        : null
    default:
      return null
  }
}

/** The band's button. A phone's bands that end by themselves, or at the PC, have none. */
export function bandAction(view: BandView, phone: boolean): BandAction | null {
  if (!phone) {
    // Nothing failed and a reconnect has nothing to reach.
    if (view.kind === 'no_pc_added') return null
    return { name: 'reconnect', label: t('connection.reconnect'), busyLabel: t('connection.reconnecting'), run: () => getDaemonControl().start() }
  }
  if (view.kind === 'no_pc_added') {
    return { name: 'add PC', label: t('pcLink.addPc'), busyLabel: t('pcLink.addPc'), run: () => usePhoneLinkStore.getState().openDialog('add') }
  }
  if (view.kind === 'not_added' && !view.removed) {
    return { name: 'cancel', label: t('peers.cancel'), busyLabel: t('pcLink.cancelling'), run: () => runAsHuman('phoneLink.removePc'), tellsRefusal: true }
  }
  return askNowAction(view)
}

/** The press of such a button at the place `where` (for the log). `about` = what is shown there now: a refusal is told only while that is still so. */
export function useBandPress(where: string, about: string): { busy: boolean; refused: string | null; press: (action: BandAction) => Promise<void> } {
  const [busy, setBusy] = useState(false)
  const [failed, setFailed] = useState<{ about: string; why: string } | null>(null)
  const press = async ({ name, run, tellsRefusal }: BandAction): Promise<void> => {
    setBusy(true)
    setFailed(null)
    try {
      await run()
    } catch (err: unknown) {
      // A failed start's cause comes back with the shell's status as `connectionError`, which shows only under a plain ①; under ②, the account
      //   band, the volume band or ① `refused` it is not read and the band itself is the signal.
      console.warn(`[${where}] ${name} failed:`, err)
      if (tellsRefusal) setFailed({ about, why: err instanceof Error ? err.message : String(err) })
    } finally {
      setBusy(false)
    }
  }
  return { busy, refused: failed?.about === about ? failed.why : null, press }
}
