// Android says there is no network, but a PC on this phone's own hotspot is reached all the same: has the PC answered since? Only its silence counts as "no
//   internet connection" (`phoneBandView`).
// - While the link reads as up the PC is asked one small question, and has some time for it. An answer that comes later takes the silence back.
// - While it is not up the PC is silent, until a refusal arrives that was not there yet when Android spoke. ★One that only repeats the refusal shown then is
//   not heard★: the shell sends the page no status that did not change.
// ADR-0554

import type { Band } from '../../src-tauri/bindings/Band'
import { agentClient } from '../api/clientFactory'
import { usePhoneLinkStore } from './phoneLinkStore'

/** How long the PC may take to answer. Unverified on a real mobile network. */
export const ANSWER_WITHIN_MS = 3000

/** What a PC says to a phone it does not let in now. */
const refuses = (band: Band | null) => band?.kind === 'not_added' || band?.kind === 'access_off'

/** Runs on a phone, once per window; returns the release. */
export function installNetworkCheck(): () => void {
  let doubted = false
  /** The band when Android said there is no network; `undefined` = it sees one, or has not said yet. */
  let bandThen: Band | null | undefined
  /** Ends the wait for the question that is out. */
  let drop = () => {}
  const say = (pcSilent: boolean) => {
    if (usePhoneLinkStore.getState().pcSilent !== pcSilent) usePhoneLinkStore.setState({ pcSilent })
  }
  const ask = () => {
    say(false)
    const timer = setTimeout(() => say(true), ANSWER_WITHIN_MS)
    drop = () => {
      clearTimeout(timer)
      say(false)
    }
    agentClient.getAgents().then(
      // Whichever question it answers: the link works now.
      () => drop(),
      // No answer either: the time decides.
      (e: unknown) => console.warn('[networkCheck] the PC could not be asked:', e),
    )
  }
  const look = () => {
    const { connectionState, connectionBand } = agentClient
    const noNetwork = usePhoneLinkStore.getState().link?.online === false
    if (!noNetwork) bandThen = undefined
    else if (bandThen === undefined) bandThen = connectionBand
    const doubt = noNetwork && connectionState === 'connected'
    if (doubt !== doubted) {
      doubted = doubt
      if (doubt) ask()
      else drop()
    }
    if (!doubt) say(noNetwork && (connectionBand === bandThen || !refuses(connectionBand)))
  }
  const releases = [usePhoneLinkStore.subscribe(look), agentClient.onConnectionStateChange(look)]
  look()
  return () => {
    for (const release of releases) release()
    drop()
    say(false)
  }
}
