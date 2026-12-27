// Theme-wide rules read from the theme.css source: color-scheme is set once on :root; the S25 row-state and state-cue tokens (PRD R60 · SD23) and the
// notice-band tokens exist in every theme with the same names — a token missing from one theme would fall back to nothing there and its cue would
// vanish in that theme only.

import { describe, expect, it } from 'vitest'

// Reads the theme.css source with Node fs — the reason and declaration shape are the same as `store/chatStyleStore.test.ts`.
declare function require(id: string): { readFileSync(p: string, enc: string): string }
declare const process: { cwd(): string }

const THEMES = ['dark', 'light', 'e-ink'] as const
const S25_TOKENS = [
  '--row-selected-bg',
  '--row-selected-fg',
  '--row-selected-muted-fg',
  '--row-selected-danger-fg',
  '--row-selected-warning-fg',
  '--row-selected-running-fg',
  '--row-selected-accent-fg',
  '--row-selected-focus-outline',
  '--row-selected-inactive-bg',
  '--row-inactive-outline',
  '--row-hover-bg',
  '--row-hover-outline',
  '--row-focus-outline',
  '--row-selected-font-weight',
  '--row-dimmed-opacity',
  '--row-dimmed-font-style',
  '--cue-warning',
  '--cue-blocking',
  '--cue-unsaved',
  '--cue-edited',
  '--cue-edited-decoration',
]

function declaredRowTokens(theme: string): string[] {
  const css = require('node:fs').readFileSync(`${process.cwd()}/src/styles/theme.css`, 'utf8').replace(/\/\*[\s\S]*?\*\//g, '')
  const blocks = [...css.matchAll(new RegExp(`:root\\[data-theme='${theme}'\\]\\s*\\{([^}]*)\\}`, 'g'))].map(m => m[1])
  return blocks.flatMap(body => [...body.matchAll(/(--(?:row|cue)-[\w-]+)\s*:/g)].map(m => m[1])).sort()
}

describe('color-scheme', () => {
  // WebView2 draws native scrollbars and form controls light unless told the scheme; one root line covers every slot, portal and window.
  it('is set once on :root from the theme token', () => {
    const css = require('node:fs').readFileSync(`${process.cwd()}/src/styles/theme.css`, 'utf8').replace(/\/\*[\s\S]*?\*\//g, '')
    expect([...css.matchAll(/:root\s*\{\s*color-scheme:\s*var\(--color-scheme\);?\s*\}/g)]).toHaveLength(1)
  })
})

describe('S25 row-state tokens', () => {
  it.each(THEMES)('the %s theme declares each row-state token exactly once', theme => {
    expect(declaredRowTokens(theme)).toEqual([...S25_TOKENS].sort())
  })

  it('e-ink marks a selected row and a dimmed row by shape, not only by colour', () => {
    const css = require('node:fs').readFileSync(`${process.cwd()}/src/styles/theme.css`, 'utf8').replace(/\/\*[\s\S]*?\*\//g, '')
    const eink = [...css.matchAll(/:root\[data-theme='e-ink'\]\s*\{([^}]*)\}/g)].map(m => m[1]).join(';')
    expect(eink).toMatch(/--row-selected-font-weight:\s*600/)
    expect(eink).toMatch(/--row-dimmed-font-style:\s*italic/)
    expect(eink).toMatch(/--row-dimmed-opacity:\s*1;/)
    // ADR-0515: an edited built-in file's name is marked by an underline there, not by colour alone.
    expect(eink).toMatch(/--cue-edited-decoration:\s*underline/)
  })
})

describe('surface, field and button tokens', () => {
  const TOKENS = [
    '--elevated-border',
    '--dialog-border-width',
    '--dialog-shadow',
    '--menu-shadow',
    '--card-shadow',
    '--field-border',
    '--on-accent',
    '--button-bg',
    '--button-border',
    '--button-bg-raised',
    '--button-border-raised',
    '--danger-fill',
    '--on-danger',
    '--scrim',
  ]
  const surfaceTokens = (theme: string): Map<string, string> => {
    const css = require('node:fs').readFileSync(`${process.cwd()}/src/styles/theme.css`, 'utf8').replace(/\/\*[\s\S]*?\*\//g, '')
    const body = [...css.matchAll(new RegExp(`:root\\[data-theme='${theme}'\\]\\s*\\{([^}]*)\\}`, 'g'))].map(m => m[1]).join(';')
    return new Map([...body.matchAll(/(--[\w-]+)\s*:\s*([^;]+)/g)].map(m => [m[1], m[2].trim()]))
  }

  it.each(THEMES)('the %s theme declares every one', theme => {
    const tokens = surfaceTokens(theme)
    expect(TOKENS.filter(name => !tokens.has(name))).toEqual([])
  })

  it('e-ink has no shadow and no scrim; a dialog is told apart by a 2px border', () => {
    const tokens = surfaceTokens('e-ink')
    expect([tokens.get('--dialog-shadow'), tokens.get('--menu-shadow'), tokens.get('--card-shadow')]).toEqual(['none', 'none', 'none'])
    expect(tokens.get('--scrim')).toBe('transparent')
    expect(tokens.get('--dialog-border-width')).toBe('2px')
  })
})

describe('notice-band tokens', () => {
  function bandTokens(theme: string): Map<string, string> {
    const css = require('node:fs').readFileSync(`${process.cwd()}/src/styles/theme.css`, 'utf8').replace(/\/\*[\s\S]*?\*\//g, '')
    const body = [...css.matchAll(new RegExp(`:root\\[data-theme='${theme}'\\]\\s*\\{([^}]*)\\}`, 'g'))].map(m => m[1]).join(';')
    return new Map([...body.matchAll(/(--band-[\w-]+)\s*:\s*([^;]+)/g)].map(m => [m[1], m[2].trim()]))
  }

  // ADR-0276: a band covers the canvas, so its surface lets nothing through.
  it.each(THEMES)('the %s theme declares all four, and both surfaces are opaque', theme => {
    const tokens = bandTokens(theme)
    expect([...tokens.keys()].sort()).toEqual(['--band-danger-bg', '--band-danger-border', '--band-warning-bg', '--band-warning-border'])
    for (const name of ['--band-danger-bg', '--band-warning-bg']) {
      expect(tokens.get(name)).toMatch(/var\(--surface-elevated\)\)?$/)
      expect(tokens.get(name)).not.toContain('transparent')
    }
  })
})
