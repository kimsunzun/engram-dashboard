// OS file paths as the screens show them — display only.

// A drive letter (C:\ · C:/ · a bare C:) or a UNC start (\\server · //server, either slash).
const WINDOWS_PATH = /^(?:[A-Za-z]:(?:[\\/]|$)|[\\/]{2}[^\\/])/

/**
 * A Windows path (drive letter or UNC) shown with "\" as its only separator; any other string unchanged. Display only — keys, commands
 * and comparisons keep the path as stored, and library virtual paths (`<mount>/<folder>/…`, `libraryPath.ts`) never go through here.
 */
export function displayOsPath(path: string): string {
  return WINDOWS_PATH.test(path) ? path.replace(/\//g, '\\') : path
}
