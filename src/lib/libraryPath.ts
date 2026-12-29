// Library virtual paths (`<mount>/<folder>/…/<name>`) as the screens show them.

/** The last part of a path — the item's own name; the path itself when it has none. */
export function lastPart(path: string): string {
  const parts = path.split('/')
  return parts[parts.length - 1] || path
}

/** A preset's shown name: its file name without the YAML extension. */
export function presetName(path: string): string {
  return lastPart(path).replace(/\.ya?ml$/i, '')
}

/**
 * Whether two library paths name the same item, as the daemon's catalog key compares them: ignoring case (platform `path_key` —
 * the screens run on Windows, whose names ignore case). An item renamed only in case keeps its identity, a well-known path's role
 * included.
 */
export function samePath(a: string, b: string): boolean {
  return a === b || pathKey(a) === pathKey(b)
}

/** Whether `path` is `folder` itself or lies in it, compared as `samePath` does. */
export function atOrUnder(path: string, folder: string): boolean {
  return samePath(path, folder) || pathKey(path).startsWith(`${pathKey(folder)}/`)
}

/** A library path's identity as `samePath` compares it — equal for two spellings of one item; a key for maps and sets. */
export function pathKey(path: string): string {
  return path.toUpperCase()
}
