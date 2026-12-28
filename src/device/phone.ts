// ADR-0551: only a phone's shell sets the attribute (`src-tauri/src/mobile/answers.rs`), before the page's scripts run. It is asked for what a phone's app
//   cannot do or alone has: one window, no local files, invokes of its own. How the person points is `pointer.ts`'s question, not this one.

export function isPhone(): boolean {
  return document.documentElement.dataset.device === 'phone'
}
