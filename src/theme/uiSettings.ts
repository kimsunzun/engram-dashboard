// Attaches the per-window theme decided by the shell: window theme (`window.setTheme`) ?? shell setting `theme.default`, computed by the shell (ADR-0265). Only a single theme field today.
// ★Changes only the value★: pours the received theme into themeManager and swaps one `data-theme`. No remount · key swap · router navigation on this path — chat is component state, so a slot remount loses the conversation permanently (ADR-0149).
// ★Read-only path★: touching the theme on screen saves nowhere and the shell's next push overwrites it; the only ways to change it are the shell commands global `settings.set theme.default` · per-window `window.setTheme`.

import { listenThen, windowIpc } from '../api/shellMirror'
import { isThemeName, type ThemeName } from '../store/themeStore'
import { themeManager } from './ThemeManager'

// The notice the shell pushes. ★Each window gets its own value★ — the shell sends it naming the destination (`src-tauri/src/commands/settings.rs`).
const EVT_UI_SETTINGS_UPDATED = 'ui:settings-updated'
// Boot query; same payload shape as the push (`{theme}`). ★No window argument★ — Tauri supplies the asking window on the shell side (a wrongly written label would take another window's theme).
const CMD_GET_UI_SETTINGS = 'get_ui_settings'

const FALLBACK: ThemeName = 'dark'

// ★The shell already folds it into one of three values — this check is a net for a broken contract★: a name not in `data-theme` would be planted and styles would not attach. `null` = unusable → `paint` keeps the current one.
function themeOf(payload: unknown, where: string): ThemeName | null {
  const raw = (payload as { theme?: unknown } | null | undefined)?.theme
  if (isThemeName(raw)) {
    return raw
  }
  console.warn(`[uiSettings] ${where}: unusable theme ${JSON.stringify(raw)} — keeping the current theme`)
  return null
}

// `null` = shell value not received — keep the attached theme (planted by the shell at window creation or received earlier). ★Do not overwrite with FALLBACK★: a light · e-ink window would turn dark. FALLBACK applies only when nothing is attached (no theme → text · border tokens empty → black on black, `main.tsx`).
function paint(theme: ThemeName | null): void {
  if (theme !== null) themeManager.apply(theme)
  else if (!isThemeName(document.documentElement.dataset.theme)) themeManager.apply(FALLBACK)
}

/**
 * One boot query + the update subscription; returns a disposer (prevents listener accumulation on unmount/HMR). Called once per window — main · pop-out · tree each pull their own value.
 */
export function installUiSettings(): () => void {
  // ★Latch so the boot query cannot overwrite a push★: a push (`window.setTheme` · `theme.default` write) during the query round trip makes the query answer staler; letting arrival order win would make the command succeed while the screen does not change.
  let pushed = false

  return listenThen(
    {
      tag: 'uiSettings',
      event: EVT_UI_SETTINGS_UPDATED,
      listen: windowIpc.listen,
      onEvent: payload => {
        pushed = true
        paint(themeOf(payload, EVT_UI_SETTINGS_UPDATED))
      },
      deaf: 'this window will not receive later theme pushes (window.setTheme · theme.default writes)',
    },
    async (_listening, isCancelled) => {
      // Asked once: if it fails the current theme stays and the next push sets the value right.
      let theme: ThemeName | null = null
      try {
        theme = themeOf(await windowIpc.invoke<unknown>(CMD_GET_UI_SETTINGS), CMD_GET_UI_SETTINGS)
      } catch (e) {
        console.warn(`[uiSettings] ${CMD_GET_UI_SETTINGS} failed — keeping the current theme:`, e)
      }
      if (!isCancelled() && !pushed) paint(theme)
    },
  )
}
