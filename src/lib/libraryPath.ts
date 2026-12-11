// Library virtual paths (`<mount>/<folder>/…/<name>`) as the screens show them.

/** The last part of a path — the item's own name; the path itself when it has none. */
export function lastPart(path: string): string {
  const parts = path.split('/')
  return parts[parts.length - 1] || path
}
