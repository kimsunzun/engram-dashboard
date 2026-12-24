// scripts/ci-paths.mjs — which changed files start no CI run: `on.push.paths` of `.github/workflows/ci.yml`, the only list (ADR-0232), read
//   from the workflow's text and applied in GitHub's order. Used by `integrate.mjs` and `affected-tests.mjs`.
// One quoted pattern a line, in three shapes, each with an optional `!`: `**`, `dir/**` and the exact path of a file. It throws on any
//   other: a pattern read wrongly would let a change through untested.
// Tests: `src/util/integrate.test.ts`.
export const WORKFLOW = '.github/workflows/ci.yml'

/** The patterns, in order. */
export function readPathFilter(yaml) {
  const text = yaml.replace(/\r\n/g, '\n').replace(/^\s*(#.*)?\n/gm, '')
  const list = text.match(/^on:\n(?: {2}.*\n)*? {2}push:\n(?: {4}.*\n)*? {4}paths:\n((?: {6}.*\n)+)/m)?.[1]
  if (!list) throw new Error(`${WORKFLOW}: no list on.push.paths found`)
  return list
    .trimEnd()
    .split('\n')
    .map((line) => {
      const pattern = line.match(/^ {6}- '(!?(?:\*\*|[\w.-]+(?:\/[\w.-]+)*(?:\/\*\*)?))'(?: +#.*)?$/)?.[1]
      if (!pattern) throw new Error(`${WORKFLOW}: cannot read this line of on.push.paths: ${line.trim()}`)
      return pattern
    })
}

const matches = (file, pattern) => pattern === '**' || (pattern.endsWith('/**') ? file.startsWith(pattern.slice(0, -2)) : file === pattern)

/** Whether a change of `file` alone starts no run: the last pattern that matches decides. */
export function isExcluded(file, patterns) {
  let runs = false
  for (const pattern of patterns) {
    const negated = pattern.startsWith('!')
    if (matches(file, negated ? pattern.slice(1) : pattern)) runs = !negated
  }
  return !runs
}
