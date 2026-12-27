/** A title-row button's tooltip with the key that runs its command there — `Title (Ctrl+T)` (VS Code), the title alone with none. */
export function withKey(title: string, key: string | null): string {
  return key === null ? title : `${title} (${key})`
}
