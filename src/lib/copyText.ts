// The one way text goes to the clipboard from a control of this app. The caller is told the outcome and decides what shows: a failure shows in
//   the agent tree and on the PC connection tab, and is only logged for a code block's copy button (`chat/CopyButton.tsx`).

/** Copies `text`; `false` = it is not on the clipboard (refused, or this page has none), logged as `[tag]`. */
export async function copyText(text: string, tag: string): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(text)
    return true
  } catch (e) {
    console.warn(`[${tag}] copy failed:`, e)
    return false
  }
}
