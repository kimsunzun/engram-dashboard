/** A key that opens the focused row's or node's menu, as the right-click does: the Menu key or Shift+F10 (PRD R50). */
export function isMenuKey(key: string, shift: boolean): boolean {
  return key === 'ContextMenu' || (key === 'F10' && shift)
}
