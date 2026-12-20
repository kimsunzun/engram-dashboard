// Library virtual paths (`<mount>/<folder>/…/<name>`) as the screens show them.

/** The last part of a path — the item's own name; the path itself when it has none. */
export function lastPart(path: string): string {
  const parts = path.split('/')
  return parts[parts.length - 1] || path
}

/**
 * Whether two library paths name the same item, as the daemon's catalog key compares them: ignoring case (platform `path_key` —
 * the screens run on Windows, whose names ignore case). An item renamed only in case keeps its identity, a well-known path's role
 * included.
 */
export function samePath(a: string, b: string): boolean {
  return a === b || a.toUpperCase() === b.toUpperCase()
}
