// Android's Back while a layer is open (`backLayers.ts`). ★The page listens only then★: with no listener the activity sends the app to the background
//   by itself (`MainActivity.kt`), also when the page hangs or has not loaded.

import { onBackButtonPress } from '@tauri-apps/api/app'
import { invoke, type PluginListener } from '@tauri-apps/api/core'

import { answerBack, backLayerOpen, subscribeBackLayers } from './backLayers'
import { isPhone } from './phone'

function onBack(): void {
  if (answerBack()) return
  // The last layer closed while this press was on its way.
  invoke('app_to_background').catch((e: unknown) => console.warn('[backButton] app_to_background failed:', e))
}

/** Returns = stop. Does nothing on a PC. */
export function installBackButton(): () => void {
  if (!isPhone()) return () => {}
  let listener: PluginListener | null = null
  let stopped = false
  // One at a time: a menu that closes while its listener is still being added must end without one.
  let work: Promise<void> = Promise.resolve()
  const follow = () => {
    work = work
      .then(async () => {
        const wanted = backLayerOpen() && !stopped
        if (wanted && listener === null) listener = await onBackButtonPress(onBack)
        else if (!wanted && listener !== null) {
          await listener.unregister()
          listener = null
        }
      })
      .catch((e: unknown) => console.warn('[backButton] listener change failed:', e))
  }
  const off = subscribeBackLayers(follow)
  follow()
  return () => {
    stopped = true
    off()
    follow()
  }
}
