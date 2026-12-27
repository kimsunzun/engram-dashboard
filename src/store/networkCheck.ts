// Android says there is no network while the link to the PC reads as up: which of the two is right? The PC is asked one small question then, and only its
//   silence counts as "no internet connection" (`phoneBandView`). An answer that comes later takes that back; a link that ends is told by its own state.
// ADR-0554

import { agentClient } from '../api/clientFactory'
import { usePhoneLinkStore } from './phoneLinkStore'

/** How long the PC may take to answer. Unverified on a real mobile network. */
export const ANSWER_WITHIN_MS = 3000

/** Runs on a phone, once per window; returns the release. */
export function installNetworkCheck(): () => void {
  let doubted = false
  /** Ends the wait for the question that is out. */
  let drop = () => {}
  const say = (pcSilent: boolean) => {
    if (usePhoneLinkStore.getState().pcSilent !== pcSilent) usePhoneLinkStore.setState({ pcSilent })
  }
  const ask = () => {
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
    const doubt = usePhoneLinkStore.getState().link?.online === false && agentClient.connectionState === 'connected'
    if (doubt === doubted) return
    doubted = doubt
    if (doubt) ask()
    else drop()
  }
  const releases = [usePhoneLinkStore.subscribe(look), agentClient.onConnectionStateChange(look)]
  look()
  return () => {
    for (const release of releases) release()
    drop()
  }
}
