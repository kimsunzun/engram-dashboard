/**
 * The UUID a test uses for the tab or slot it calls `name` (up to 14 ASCII characters), the same one each time: slot commands take nothing else
 * (`requireCoords`). Each has a letter, so its spelling in capitals is another text.
 */
export function uuidOf(name: string): string {
  const hex = ['e', ...[...name].map(char => char.charCodeAt(0).toString(16).padStart(2, '0'))].join('').padEnd(32, '0')
  return hex.replace(/^(.{8})(.{4})(.{4})(.{4})(.{12})$/, '$1-$2-$3-$4-$5')
}
