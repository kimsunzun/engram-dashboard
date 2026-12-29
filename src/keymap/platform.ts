// The OS decisions of the default key rows: an owner whose keys differ registers the rows of the platform it runs on.

export function isWindowsPlatform(): boolean {
  return /^Win/.test(navigator.platform)
}

export function isMacPlatform(): boolean {
  return /^Mac/.test(navigator.platform)
}
