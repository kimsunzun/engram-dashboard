// Theme-wide rules read from the theme.css source: color-scheme is set once on :root; the S25 row-state and state-cue tokens (PRD R60 · SD23) and the
// notice-band tokens exist in every theme with the same names, in its own rules or once for all — a token missing from one theme would fall back to nothing
// there and its cue would vanish in that theme only.

import { describe, expect, it } from 'vitest'

import { THEME_NAMES as THEMES } from '../store/themeStore'
import { rules } from './testing/sources'

const css = rules('src/styles/theme.css')

/** Every declaration that reaches `theme`: those of the plain `:root` rules, then the theme's own. */
function declarationsFor(theme: string): [name: string, value: string][] {
  const bodies = (selector: string) => [...css.matchAll(new RegExp(`${selector}\\s*\\{([^}]*)\\}`, 'g'))].map(m => m[1])
  return [...bodies(':root'), ...bodies(`:root\\[data-theme='${theme}'\\]`)].flatMap(body =>
    [...body.matchAll(/(--[\w-]+)\s*:\s*([^;]+)/g)].map((m): [string, string] => [m[1], m[2].trim()]),
  )
}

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
  '--row-waiting-opacity',
  '--cue-warning',
  '--cue-blocking',
  '--cue-unsaved',
  '--cue-edited',
  '--cue-edited-decoration',
]

const declaredRowTokens = (theme: string): string[] =>
  declarationsFor(theme).map(([name]) => name).filter(name => /^--(?:row|cue)-/.test(name)).sort()

describe('color-scheme', () => {
  // WebView2 draws form controls, and a phone its scroll bars, light unless told the scheme; one root line covers every slot, portal and window.
  it('is set once on :root from the theme token', () => {
    expect([...css.matchAll(/:root\s*\{\s*color-scheme:\s*var\(--color-scheme\);?\s*\}/g)]).toHaveLength(1)
  })
})

describe('S25 row-state tokens', () => {
  it.each(THEMES)('the %s theme declares each row-state token exactly once', theme => {
    expect(declaredRowTokens(theme)).toEqual([...S25_TOKENS].sort())
  })

  it('e-ink marks a selected row and a dimmed row by shape, not only by colour', () => {
    const eink = [...css.matchAll(/:root\[data-theme='e-ink'\]\s*\{([^}]*)\}/g)].map(m => m[1]).join(';')
    expect(eink).toMatch(/--row-selected-font-weight:\s*600/)
    expect(eink).toMatch(/--row-dimmed-font-style:\s*italic/)
    expect(eink).toMatch(/--row-dimmed-opacity:\s*1;/)
    // A row that waits for an answer: its turning symbol says it.
    expect(eink).toMatch(/--row-waiting-opacity:\s*1;/)
    // ADR-0515: an edited built-in file's name is marked by an underline there, not by colour alone.
    expect(eink).toMatch(/--cue-edited-decoration:\s*underline/)
  })
})

// ADR-0546 decision 8 · ADR-0148: in e-ink nothing is seen through and nothing is faded.
describe('a slot without its agent, in e-ink', () => {
  const unavailable = rules('src/components/slot/slotUnavailable.css')
  const look = (selector: string) => {
    const [, body] = unavailable.match(new RegExp(`:root\\[data-theme='e-ink'\\] ${selector} \\{([^}]*)\\}`)) ?? []
    return new Map([...(body ?? '').matchAll(/([\w-]+):\s*([^;]+);/g)].map(m => [m[1], m[2]] as const))
  }

  it('changes no other theme', () => {
    const selectors = [...unavailable.matchAll(/([^{}]+)\{[^{}]*\}/g)].map(m => m[1].trim())
    expect(selectors).toHaveLength(3)
    expect(selectors.filter(selector => !selector.startsWith(":root[data-theme='e-ink'] "))).toEqual([])
  })

  it('the veil has no tint, and its symbol is on a solid card with a 2px border', () => {
    expect([...look('\\.slot-veil')]).toEqual([['background', 'none']])
    const card = look('\\.slot-veil-card')
    expect(card.get('background')).toBe('var(--bg)')
    expect(card.get('border')).toBe('2px solid var(--border)')
  })

  it('the chat box is unavailable as every other field is: dashed and italic, at full strength', () => {
    const field = [...rules('src/components/ui/uiParts.css').matchAll(/([^{}]+)\{([^{}]*)\}/g)]
      .filter(m => m[1].includes("[data-theme='e-ink']") && m[1].includes('.ui-input') && m[1].includes("[aria-disabled='true']"))
      .flatMap(m => [...m[2].matchAll(/([\w-]+):\s*([^;]+);/g)].map(d => [d[1], d[2]] as const))
    expect(field.length).toBeGreaterThan(0)
    expect(look('\\.chat-input:disabled')).toEqual(new Map(field))
  })
})

// ADR-0546 decision 8
describe('the + of an empty slot', () => {
  it('is faint in dark and light, at full strength in e-ink', () => {
    const opacity = (theme: string) => new Map(declarationsFor(theme)).get('--empty-slot-icon-opacity')
    expect(Object.fromEntries(THEMES.map(theme => [theme, opacity(theme)]))).toEqual({ dark: '0.5', light: '0.5', 'e-ink': '1' })
  })
})

describe('surface, field and button tokens', () => {
  const TOKENS = [
    '--elevated-border',
    '--dialog-border-width',
    '--dialog-shadow',
    '--menu-shadow',
    '--card-shadow',
    '--graph-node-shadow',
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
  const surfaceTokens = (theme: string): Map<string, string> => new Map(declarationsFor(theme))

  it.each(THEMES)('the %s theme declares every one', theme => {
    const tokens = surfaceTokens(theme)
    expect(TOKENS.filter(name => !tokens.has(name))).toEqual([])
  })

  it('e-ink has no shadow and no scrim; a dialog is told apart by a 2px border', () => {
    const tokens = surfaceTokens('e-ink')
    expect([tokens.get('--dialog-shadow'), tokens.get('--menu-shadow'), tokens.get('--card-shadow'), tokens.get('--graph-node-shadow')]).toEqual(['none', 'none', 'none', 'none'])
    expect(tokens.get('--scrim')).toBe('transparent')
    expect(tokens.get('--dialog-border-width')).toBe('2px')
  })
})

describe('notice-band tokens', () => {
  const bandTokens = (theme: string): Map<string, string> => new Map(declarationsFor(theme).filter(([name]) => name.startsWith('--band-')))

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
