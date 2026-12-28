// Test helper: the app's sources read from disk as text, without their comments.

// The project has no node types. A const, not a function: `scripts/harness-word-gate.mjs` reads `require(` before a name as a computed import, and
// then takes every test helper for shipped code.
declare const require: (id: string) => {
  readFileSync(p: string, enc: string): string
  readdirSync(p: string, opts: { recursive: true }): string[]
}
declare const process: { cwd(): string }

/** A file without its block comments; `path` is relative to the repository root. */
export const rules = (path: string): string =>
  require('node:fs').readFileSync(`${process.cwd()}/${path}`, 'utf8').replace(/\/\*[\s\S]*?\*\//g, '')

/** The shipped style and component sources, relative to `src`. */
export function sources(): string[] {
  const files = require('node:fs')
    .readdirSync(`${process.cwd()}/src`, { recursive: true })
    .map(path => path.replace(/\\/g, '/'))
    .filter(path => /\.(tsx?|css)$/.test(path) && !path.includes('.test.'))
  if (files.length <= 100) throw new Error(`only ${files.length} sources found`)
  return files
}
