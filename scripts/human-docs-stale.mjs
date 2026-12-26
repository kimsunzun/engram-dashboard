// Prints, for each picture page in docs/human/, how many commits changed its sources after it was drawn. Committed changes
// only. Read-only; nothing runs it by itself.
//   node scripts/human-docs-stale.mjs
// A page names its sources in <meta name="drawn-at"> (commit) and <meta name="drawn-from"> (space-separated paths).
import { execFileSync } from 'node:child_process'
import { existsSync, readdirSync, readFileSync } from 'node:fs'
import { join } from 'node:path'

const root = execFileSync('git', ['rev-parse', '--show-toplevel'], { encoding: 'utf8' }).trim()
const dir = join(root, 'docs', 'human')
const meta = (html, name) => html.match(new RegExp(`<meta name="${name}" content="([^"]*)"`))?.[1]

for (const page of readdirSync(dir).filter((f) => f.endsWith('.html') && f !== 'index.html')) {
  const html = readFileSync(join(dir, page), 'utf8')
  const at = meta(html, 'drawn-at')
  const from = meta(html, 'drawn-from')?.split(' ').filter(Boolean) ?? []
  if (!at || from.length === 0) {
    console.log(`${page}: no drawn-at / drawn-from`)
    continue
  }
  // A renamed or deleted source would otherwise pass as "unchanged" once its last commit is behind drawn-at.
  const missing = from.filter((p) => !existsSync(join(root, p)))
  const log = execFileSync('git', ['log', '--oneline', `${at}..HEAD`, '--', ...from], { cwd: root, encoding: 'utf8' })
  const count = log.split('\n').filter(Boolean).length
  const notes = [count ? `${count} commits since ${at}` : `up to date (${at})`]
  if (missing.length) notes.push(`missing: ${missing.join(', ')}`)
  console.log(`${page}: ${notes.join(' · ')}`)
}
