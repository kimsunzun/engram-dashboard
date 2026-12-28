import { create } from 'zustand'

/** The one list of the themes, spelled and ordered as the shell's `UiTheme::ALL` — a test in `src-tauri/src/ui_theme.rs` reads this line. */
export const THEME_NAMES = ['dark', 'light', 'e-ink'] as const

export type ThemeName = (typeof THEME_NAMES)[number]

export function isThemeName(raw: unknown): raw is ThemeName {
  return typeof raw === 'string' && (THEME_NAMES as readonly string[]).includes(raw)
}

interface ThemeState {
  theme: ThemeName
  setTheme: (name: ThemeName) => void
}

export const useThemeStore = create<ThemeState>((set) => ({
  theme: 'dark',
  setTheme: (name) => {
    document.documentElement.setAttribute('data-theme', name)
    set({ theme: name })
  },
}))
