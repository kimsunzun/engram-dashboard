/** The one OS decision of the default key rows: an owner whose keys differ on macOS registers the rows of the platform it runs on. */
export function isMacPlatform(): boolean {
  return /^Mac/.test(navigator.platform)
}
