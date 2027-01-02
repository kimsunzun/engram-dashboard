// Contrast of the theme tokens, computed from the css sources (ADR-0546) — only over the pairs a screen really draws: text 4.5:1; a field's
// line, a status symbol, an icon, a focus outline and the window buttons of an inactive window 3:1.
// The colours inside a selected row come from the row look itself (rowStates.css), so a token it forgets to redefine fails here.

import { describe, expect, it } from 'vitest'

import { THEME_NAMES as THEMES, type ThemeName as Theme } from '../store/themeStore'
import { rules, sources } from './testing/sources'

type Env = Map<string, string>
type Rgba = [number, number, number, number]

const themeCss = rules('src/styles/theme.css')
const rowCss = rules('src/styles/rowStates.css')
const tintCss = rules('src/components/slot/richBranding.css')

/** The bodies of every rule whose selector is exactly `selector`, at the top level or right inside `css`; nested rules stay in them. */
function bodies(css: string, selector: string): string[] {
  const found: string[] = []
  let from = 0
  for (let open = css.indexOf('{'); open >= 0; open = css.indexOf('{', from)) {
    let depth = 1
    let end = open + 1
    for (; depth > 0; end += 1) {
      if (end >= css.length) throw new Error('a block is not closed')
      if (css[end] === '{') depth += 1
      else if (css[end] === '}') depth -= 1
    }
    if (css.slice(from, open).split(';').pop()!.trim() === selector) found.push(css.slice(open + 1, end - 1))
    from = end
  }
  if (found.length === 0) throw new Error(`no rule ${selector}`)
  return found
}

/** Every declaration of the rules with exactly this selector, without those of the rules nested in them. */
function declarations(css: string, selector: string): Map<string, string> {
  const own = bodies(css, selector).map(body => body.replace(/[^;{}]+\{[^{}]*\}/g, ''))
  return new Map(own.flatMap(body => [...body.matchAll(/([\w-]+)\s*:\s*([^;]+);/g)].map(d => [d[1], d[2].trim()] as const)))
}

/** The custom properties among them. */
const declared = (css: string, selector: string): Env => new Map([...declarations(css, selector)].filter(([name]) => name.startsWith('--')))

/** The computed custom properties of an element that declares `own` under `parent`: a `var()` reads the element itself, then what it inherits. */
function computed(own: Env, parent: Env = new Map()): Env {
  const done: Env = new Map(parent)
  const open = new Set<string>()
  const settled = new Set<string>()
  const value = (name: string): string => {
    if (!own.has(name) || settled.has(name)) {
      const inherited = done.get(name)
      if (inherited === undefined) throw new Error(`${name} is not defined`)
      return inherited
    }
    if (open.has(name)) throw new Error(`${name} refers to itself`)
    open.add(name)
    const out = own.get(name)!.replace(/var\((--[\w-]+)\)/g, (_, ref: string) => value(ref))
    done.set(name, out)
    settled.add(name)
    return out
  }
  for (const name of own.keys()) value(name)
  return done
}

function parseColor(text: string): Rgba {
  const css = text.trim()
  if (css === 'transparent') return [0, 0, 0, 0]
  const hex = /^#([0-9a-f]{3,8})$/i.exec(css)?.[1]
  if (hex) {
    const full = hex.length <= 4 ? [...hex].map(c => c + c).join('') : hex
    const [r, g, b, a = 255] = full.match(/../g)!.map(pair => parseInt(pair, 16))
    return [r, g, b, a / 255]
  }
  const mix = /^color-mix\(in srgb, (.+) ([\d.]+)%, (.+)\)$/.exec(css)
  if (mix) {
    const [one, two] = [parseColor(mix[1]), parseColor(mix[3])]
    const share = Number(mix[2]) / 100
    const alpha = one[3] * share + two[3] * (1 - share)
    const channel = (i: 0 | 1 | 2) => (one[i] * one[3] * share + two[i] * two[3] * (1 - share)) / alpha
    return [channel(0), channel(1), channel(2), alpha]
  }
  throw new Error(`not a colour this test reads: ${css}`)
}

const over = (top: Rgba, under: Rgba): Rgba => {
  const channel = (i: 0 | 1 | 2) => top[i] * top[3] + under[i] * (1 - top[3])
  return [channel(0), channel(1), channel(2), 1]
}

function luminance([r, g, b]: Rgba): number {
  const linear = (v: number) => (v / 255 <= 0.04045 ? v / 255 / 12.92 : ((v / 255 + 0.055) / 1.055) ** 2.4)
  return 0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
}

function contrast(one: Rgba, two: Rgba): number {
  const [light, dark] = [luminance(one), luminance(two)].sort((a, b) => b - a)
  return (light + 0.05) / (dark + 0.05)
}

const rootOf = (theme: Theme): Env =>
  computed(new Map([...declared(themeCss, ':root'), ...declared(themeCss, `:root[data-theme='${theme}']`), ...declared(rowCss, ':root')]))
const selectedRowOf = (root: Env): Env => computed(declared(rowCss, '@utility row-selected-look'), root)
const ownFillOf = (row: Env): Env => computed(declared(rowCss, '.row-own-fill'), row)

const colour = (env: Env, token: string): Rgba => {
  const value = env.get(token)
  if (value === undefined) throw new Error(`${token} is not defined`)
  return parseColor(value)
}
/** The colour of an outline token (`1px solid <colour>`). */
const lineColour = (env: Env, token: string): Rgba => parseColor(env.get(token)!.replace(/^\d+px solid /, ''))

interface Pair {
  what: string
  ratio: number
  atLeast: number
}

function drawnPairs(theme: Theme): Pair[] {
  const root = rootOf(theme)
  const row = selectedRowOf(root)
  const inRowControl = ownFillOf(row)
  const pairs: Pair[] = []
  const check = (atLeast: number, env: Env, tokens: string[], surfaces: Record<string, Rgba>) => {
    for (const token of tokens) {
      for (const [name, surface] of Object.entries(surfaces)) {
        pairs.push({ what: `${token} on ${name}`, ratio: contrast(over(colour(env, token), surface), surface), atLeast })
      }
    }
  }
  const page = colour(root, '--bg')
  const panel = colour(root, '--bg-secondary')
  const elevated = colour(root, '--surface-elevated')
  const hovered = over(colour(root, '--row-hover-bg'), page)
  const hoveredElevated = over(colour(root, '--row-hover-bg'), elevated)
  const unfocused = colour(root, '--row-selected-inactive-bg')
  const selected = colour(row, '--row-selected-bg')
  const tabBar = colour(root, '--tab-bar-bg')
  const tabHover = over(colour(root, '--tab-hover-bg'), tabBar)

  const rowSurfaces = { page, panel, elevated, 'hovered row': hovered, 'hovered row in a popup': hoveredElevated, 'unfocused selected row': unfocused }
  check(4.5, root, ['--text', '--text-muted', '--status-danger', '--status-blocked', '--cue-warning', '--cue-blocking'], rowSurfaces)
  check(4.5, root, ['--accent'], { page, elevated, 'hovered row': hovered, 'unfocused selected row': unfocused })
  check(4.5, root, ['--cue-edited', '--cue-unsaved'], { page, 'hovered row': hovered, 'unfocused selected row': unfocused })
  check(4.5, root, ['--usage-ok', '--usage-warn', '--usage-danger', '--usage-none'], { page, elevated })
  check(3, root, ['--status-running'], rowSurfaces)
  check(3, root, ['--field-border'], { page, elevated })

  const inRow = ['--text', '--text-muted', '--status-danger', '--status-blocked', '--accent', '--cue-warning', '--cue-blocking', '--cue-unsaved', '--cue-edited']
  check(4.5, row, inRow, { 'selected row': selected })
  check(3, row, ['--status-running'], { 'selected row': selected })

  // A search hit (`.library-list-hit`): its own text colour on its own wash, on every state of a list row.
  const hit = declarations(rules('src/slots/library/list/libraryList.css'), '.library-list-hit')
  for (const [name, env, under] of [
    ['a row', root, page],
    ['a hovered row', root, hovered],
    ['an unfocused selected row', root, unfocused],
    ['a selected row', row, selected],
  ] as const) {
    const drawn = computed(new Map([['--hit-text', hit.get('color')!], ['--hit-fill', hit.get('background')!]]), env)
    check(4.5, drawn, ['--hit-text'], { [`a search hit on ${name}`]: over(colour(drawn, '--hit-fill'), under) })
  }

  // A hovered button inside a selected row.
  check(4.5, row, ['--text', '--text-muted'], { 'hovered button in a selected row': over(colour(row, '--row-hover-bg'), selected) })
  // A thin line (a chip's border) has no floor of its own; it has to be there at all.
  check(1.5, row, ['--border'], { 'selected row': selected })

  const field = colour(inRowControl, '--bg')
  const button = colour(inRowControl, '--button-bg')
  const raisedButton = colour(inRowControl, '--button-bg-raised')
  check(4.5, inRowControl, inRow, { 'field in a selected row': field })
  check(4.5, inRowControl, ['--text', '--status-danger'], { 'button in a selected row': button, 'raised button in a selected row': raisedButton })
  check(4.5, root, ['--text', '--text-muted', '--status-danger'], { button, 'raised button': raisedButton })
  check(4.5, root, ['--on-accent'], { 'accent fill': colour(root, '--accent') })
  check(4.5, root, ['--on-danger'], { 'danger fill': colour(root, '--danger-fill') })

  check(4.5, root, ['--tab-text', '--tab-text-inactive'], { 'tab bar': tabBar })
  check(4.5, root, ['--tab-text'], { 'hovered tab': tabHover, page })
  check(3, root, ['--chrome-inactive-fg'], { 'tab bar': tabBar })
  // The icon of a small window, also on its hovered title, and dimmed there while the window is not in front.
  check(3, root, ['--tab-text-inactive', '--chrome-inactive-fg'], { 'hovered tab': tabHover })
  check(4.5, root, ['--chrome-number-fg', '--caption-fg'], { 'tab bar': tabBar })
  // Whether the window is in front or not: a hovered glyph is never the dimmed one.
  check(4.5, root, ['--text'], { 'hovered window button': over(colour(root, '--caption-hover-bg'), tabBar) })
  check(3, root, ['--grey-bar-text'], { 'hovered + of the tab bar': over(colour(root, '--tab-button-hover-bg'), tabBar) })
  check(4.5, root, ['--text'], {
    'hovered button of the shown tab': over(colour(root, '--tab-button-hover-bg'), page),
    'hovered button of a hovered tab': over(colour(root, '--tab-button-hover-bg'), tabHover),
  })
  check(4.5, root, ['--caption-close-hover-fg'], { 'hovered close button': colour(root, '--caption-close-hover-bg') })

  // Reference graph: a node, its problem badge, the problem banner.
  const node = colour(root, '--graph-node-bg')
  check(4.5, root, [...root.keys()].filter(name => name.startsWith('--graph-kind-')), { 'graph node': node })
  check(4.5, root, ['--text', '--text-muted', '--graph-problem', '--graph-mount-state'], { 'graph node': node })
  check(4.5, root, ['--bg'], { 'graph badge': colour(root, '--graph-problem') })
  check(4.5, root, ['--graph-problem'], { 'graph banner': over(parseColor(`color-mix(in srgb, ${root.get('--graph-problem')} 10%, transparent)`), page) })

  check(3, root, ['--usage-vendor-claude', '--usage-vendor-codex'], { page, elevated })

  for (const [band, icon] of [['--band-danger-bg', '--status-danger'], ['--band-warning-bg', '--status-blocked']]) {
    check(4.5, root, ['--text'], { [band]: colour(root, band), [`hovered button on ${band}`]: over(colour(root, '--tab-button-hover-bg'), colour(root, band)) })
    check(3, root, [icon], { [band]: colour(root, band) })
  }

  for (const [name, surface] of Object.entries({ page, 'hovered row': hovered, 'unfocused selected row': unfocused })) {
    pairs.push({ what: `--row-focus-outline on ${name}`, ratio: contrast(lineColour(root, '--row-focus-outline'), surface), atLeast: 3 })
  }
  pairs.push({ what: '--row-focus-outline on selected row', ratio: contrast(lineColour(row, '--row-focus-outline'), selected), atLeast: 3 })

  if (theme === 'e-ink') {
    // The card of the absence veil (`SlotUnavailableVeil.tsx`): its symbol, and its edge on a light slot.
    const card = declarations(rules('src/components/slot/slotUnavailable.css'), ":root[data-theme='e-ink'] .slot-veil-card")
    const drawn = computed(new Map([['--card', card.get('background')!], ['--card-line', card.get('border')!.replace(/^\d+px solid /, '')]]), root)
    check(3, drawn, ['--text-muted', '--card-line'], { 'veil card': colour(drawn, '--card') })
    check(3, drawn, ['--card-line'], { page })
  }

  if (theme !== 'e-ink') {
    // The codex chat panel tints its own page and its boxes (richBranding.css); e-ink takes the tint off.
    const tinted = computed(declared(tintCss, '.rich-tint-codex'), computed(declared(tintCss, ':root'), root))
    const [tintedPage, tintedBox] = [colour(tinted, '--bg'), colour(tinted, '--surface-elevated')]
    check(4.5, tinted, ['--text', '--text-muted', '--status-danger', '--status-blocked', '--accent'], { 'codex page': tintedPage, 'codex box': tintedBox })
    check(3, tinted, ['--field-border'], { 'codex page': tintedPage })
  }
  return pairs
}

describe('theme contrast', () => {
  it.each(THEMES)('every drawn pair of the %s theme reaches its floor', theme => {
    const pairs = drawnPairs(theme)
    expect(pairs.length).toBeGreaterThan(80)
    const low = pairs.filter(p => p.ratio < p.atLeast).map(p => `${p.what}: ${p.ratio.toFixed(2)} < ${p.atLeast}`)
    expect(low).toEqual([])
  })
})

/** What a rule paints itself: its declarations that are not custom properties. */
const painted = (css: string, selector: string) => Object.fromEntries([...declarations(css, selector)].filter(([name]) => !name.startsWith('--')))

// jsdom computes no cascade, so the declarations themselves are held here.
describe('the looks of rowStates.css', () => {
  it('a selected row has the selected fill, text and weight; an unfocused one the grey fill, the weight and the line of e-ink', () => {
    expect(painted(rowCss, '@utility row-selected-look')).toEqual({
      background: 'var(--row-selected-bg)',
      color: 'var(--row-selected-fg)',
      'font-weight': 'var(--row-selected-font-weight)',
    })
    expect(painted(rowCss, '@utility row-selected-inactive-look')).toEqual({
      background: 'var(--row-selected-inactive-bg)',
      'font-weight': 'var(--row-selected-font-weight)',
    })
    expect(painted(bodies(rowCss, '@utility row-selected-inactive-look')[0], '&:not(:focus-visible)')).toEqual({
      outline: 'var(--row-inactive-outline)',
      'outline-offset': '-1px',
    })
  })

  it('the two classes are the two looks, outside every layer, so a hover utility does not repaint them', () => {
    expect(bodies(rowCss, '.row-selected').map(body => body.trim())).toEqual(['@apply row-selected-look;'])
    expect(bodies(rowCss, '.row-selected-inactive').map(body => body.trim())).toEqual(['@apply row-selected-inactive-look;'])
  })

  // The line has the row's colour: any part of it outside the fill lies on the page (e-ink: white on white).
  it('the focus line of a selected row is drawn whole inside its fill, by the look and by the lists that draw it themselves', () => {
    const widest = Math.max(
      ...THEMES.flatMap(theme => ['--row-focus-outline', '--row-selected-focus-outline'].map(name => parseInt(rootOf(theme).get(name)!, 10))),
    )
    expect(widest).toBe(2)
    const list = rules('src/slots/library/list/libraryList.css')
    const ownLine = /([^{}]+)\{[^{}]*outline: var\(--row-focus-outline\)/.exec(list)![1].trim()
    const offsets = {
      look: declarations(bodies(rowCss, '@utility row-selected-look')[0], '&:focus-visible:not(.ui-press)').get('outline-offset'),
      list: declarations(list, ownLine).get('outline-offset'),
      tree: /outline: 'var\(--row-focus-outline\)', outlineOffset: (-?\d+)/.exec(rules('src/slots/library/tree/LibraryTreePane.tsx'))?.[1],
      agents: /outline: 'var\(--row-focus-outline\)', outlineOffset: (-?\d+)/.exec(rules('src/components/agent/AgentList.tsx'))?.[1],
      slotRoot: `-${/-outline-offset-(\d+) focus-visible:\[outline:var\(--row-focus-outline\)\]/.exec(rules('src/components/layout/LayoutLeaf.tsx'))?.[1]}`,
    }
    for (const [where, offset] of Object.entries(offsets)) expect(parseInt(offset ?? '0', 10), where).toBeLessThanOrEqual(-widest)
    // A new place that draws the line has to come into this test.
    expect(sources().filter(path => /(?<![\w-])outline: ?'?var\(--row-focus-outline\)/.test(rules(`src/${path}`))).sort()).toEqual([
      'components/agent/AgentList.tsx',
      'components/layout/LayoutLeaf.tsx', // the root of a slot that shows nothing focusable
      'components/preset/EditorRow.tsx', // on the row itself, so the look's offset applies
      'slots/library/list/libraryList.css',
      'slots/library/tree/LibraryTreePane.tsx',
    ])
  })

  it.each(THEMES)('%s: a control with its own fill gets back every token the row redefines, and the page text colour', theme => {
    const root = rootOf(theme)
    const control = ownFillOf(selectedRowOf(root))
    for (const name of declared(rowCss, '@utility row-selected-look').keys()) expect(control.get(name), name).toBe(root.get(name))
    expect(painted(bodies(rowCss, '@layer base')[0], '.row-own-fill')).toEqual({ color: 'var(--text)' })
  })

  it('e-ink draws the hover line on what the hover utility and the library list fill', () => {
    const utility = [...rowCss.matchAll(/([^{}]+)\{([^{}]*)\}/g)].filter(m => m[1].includes("[class*='hover:bg-[var(--row-hover-bg)]']:hover"))
    expect(utility.map(m => [m[1].trim().startsWith(":root[data-theme='e-ink'] "), /outline: var\(--row-hover-outline\);\s*outline-offset: -1px;/.test(m[2])])).toEqual([[true, true]])
    expect(painted(rules('src/slots/library/list/libraryList.css'), '.library-list-row:hover')).toMatchObject({
      background: 'var(--row-hover-bg)',
      outline: 'var(--row-hover-outline)',
    })
  })
})

describe('index.css', () => {
  it('loads the tokens and the row looks', () => {
    const imports = [...rules('src/index.css').matchAll(/@import\s+['"]([^'"]+)['"]/g)].map(m => m[1])
    expect(imports).toEqual(expect.arrayContaining(['./styles/theme.css', './styles/rowStates.css']))
  })

  // A utility whose name is not mapped is not generated and paints nothing, without an error.
  it('maps every Tailwind colour name to its token', () => {
    expect(Object.fromEntries(declared(rules('src/index.css'), '@theme inline'))).toMatchObject({
      '--color-background': 'var(--bg)',
      '--color-foreground': 'var(--text)',
      '--color-muted': 'var(--text-muted)',
      '--color-border': 'var(--border)',
      '--color-accent': 'var(--accent)',
      '--color-elevated': 'var(--surface-elevated)',
      '--color-elevated-border': 'var(--elevated-border)',
      '--color-field-border': 'var(--field-border)',
      '--color-button-raised': 'var(--button-bg-raised)',
      '--color-button-border-raised': 'var(--button-border-raised)',
      '--color-danger': 'var(--status-danger)',
      '--color-running': 'var(--status-running)',
    })
  })

  it('maps no colour name that no utility class and no rule uses', () => {
    const used = sources()
      .filter(path => path !== 'index.css')
      .map(path => rules(`src/${path}`))
      .join('\n')
    const unused = [...declared(rules('src/index.css'), '@theme inline').keys()].filter(name => {
      const color = name.replace('--color-', '')
      const utility = `(?:bg|text|border(?:-[trblxyse])?|outline|ring|fill|stroke|divide|placeholder|caret|accent|decoration|from|via|to|shadow)-${color}(?![\\w-])`
      return !new RegExp(`(?<![\\w-])${utility}|var\\(${name}\\)`).test(used)
    })
    expect(unused).toEqual([])
  })
})

// ADR-0588
describe('the ring of the focused slot', () => {
  it.each(THEMES)('%s: one of its lines is seen (3:1) on the page, on a terminal and on the codex panel, and its outer one is the field line', theme => {
    const root = rootOf(theme)
    const lines = root
      .get('--slot-focus-ring')!
      .split(/, (?=inset)/)
      .map(line => /^inset 0 0 0 (\d)px (.+)$/.exec(line)!)
      .map(([, width, line]) => ({ width, colour: parseColor(line) }))
    expect(lines.map(line => line.width)).toEqual(theme === 'e-ink' ? ['1', '2'] : ['1'])
    expect(lines[0].colour).toEqual(colour(root, '--grey-field-line'))
    const tint = theme === 'e-ink' ? ":root[data-theme='e-ink'] .rich-tint-codex" : '.rich-tint-codex'
    const surfaces = {
      page: colour(root, '--bg'),
      terminal: parseColor(/TERMINAL_BACKGROUND = '(#[0-9a-f]{6})'/.exec(rules('src/components/slot/TerminalSlot.tsx'))![1]),
      codex: colour(computed(declared(tintCss, tint), computed(declared(tintCss, ':root'), root)), '--bg'),
    }
    for (const [where, surface] of Object.entries(surfaces)) {
      expect(Math.max(...lines.map(line => contrast(line.colour, surface))), where).toBeGreaterThanOrEqual(3)
    }
  })
})

describe('surfaces', () => {
  // ADR-0546: --bg-secondary is the page's own colour, so a raised surface painted with it has no edge.
  it('only the agent tree paints --bg-secondary', () => {
    const users = sources().filter(path => /background: ?'?var\(--bg-secondary\)|\bbg-surface\b/.test(rules(`src/${path}`)))
    expect(users).toEqual(['components/agent/AgentList.tsx'])
  })

  it('no component has a Tailwind palette colour or a shadow colour of its own', () => {
    const own = /\b(?:text|bg|border)-(?:red|green|yellow|amber|orange|blue|gray|zinc|neutral|slate)-\d{2,3}\b|boxShadow: '[^']*rgba?\(/
    expect(sources().filter(path => own.test(rules(`src/${path}`)))).toEqual([])
  })

  it('the codex panel tints its raised boxes one step more than its page; e-ink takes the whole tint off', () => {
    for (const theme of THEMES) {
      const root = rootOf(theme)
      const base = computed(declared(tintCss, ':root'), root)
      const tinted = computed(declared(tintCss, theme === 'e-ink' ? ":root[data-theme='e-ink'] .rich-tint-codex" : '.rich-tint-codex'), base)
      for (const name of ['--bg', '--surface-elevated']) {
        if (theme === 'e-ink') expect(tinted.get(name), name).toBe(root.get(name))
        else expect(tinted.get(name), `${theme} ${name}`).not.toBe(root.get(name))
      }
      if (theme !== 'e-ink') expect(contrast(colour(tinted, '--surface-elevated'), colour(tinted, '--bg')), theme).toBeGreaterThan(1.02)
    }
  })
})

// The dark values are the user's drawing; light repeats its contrast; e-ink stays black and white (ADR-0546 decision 8).
describe('the tab separator and the graph node', () => {
  it('are the drawn values in dark', () => {
    const dark = rootOf('dark')
    expect(['--tab-separator', '--graph-node-bg', '--graph-node-border', '--graph-node-shadow'].map(name => dark.get(name))).toEqual(['#4e4e4e', '#303030', '#525252', '0 2px 5px #0005'])
  })

  it('stand out in light from what is under them as much as in dark', () => {
    const root = rootOf('light')
    const ratio = (one: string, two: string) => contrast(colour(root, one), colour(root, two))
    expect(ratio('--tab-separator', '--tab-bar-bg')).toBeCloseTo(1.52, 1)
    expect(ratio('--graph-node-bg', '--bg')).toBeCloseTo(1.25, 1)
    expect(ratio('--graph-node-border', '--bg')).toBeCloseTo(2.11, 1)
    expect(ratio('--graph-node-border', '--graph-node-bg')).toBeCloseTo(1.69, 1)
  })

  it('in e-ink are a black separator and a paper node with a black line and no shadow', () => {
    const eink = rootOf('e-ink')
    const [ink, paper] = [eink.get('--text'), eink.get('--bg')]
    expect(['--tab-separator', '--graph-node-bg', '--graph-node-border', '--graph-node-shadow'].map(name => eink.get(name))).toEqual([ink, paper, ink, 'none'])
  })
})

describe('reference graph', () => {
  it('a node is drawn with its own fill, line and shadow; what is dimmed keeps 30%', () => {
    const css = rules('src/slots/reference-graph/referenceGraph.css')
    const node = declarations(css, '.rg-node')
    expect(['background', 'border', 'box-shadow'].map(name => node.get(name))).toEqual(['var(--graph-node-bg)', '1px solid var(--graph-node-border)', 'var(--graph-node-shadow)'])
    expect(declarations(css, '.rg-root').get('--rg-dim-opacity')).toBe('0.3')
    expect(declarations(css, ".rg-node[data-dimmed='true']").get('opacity')).toBe('var(--rg-dim-opacity)')
  })

  // As drawn: the stroke, thinned by the opacity of the class the edge has. A lit edge has none, also one of the kinds that are quiet
  //   otherwise (`edgeClass`, `viewState.test.ts`).
  it.each(THEMES)('%s: a plain edge is well seen on the page, a quiet one still seen, a lit one far above a plain one', theme => {
    const root = rootOf(theme)
    const page = colour(root, '--bg')
    const quietShare = Number(declarations(rules('src/slots/reference-graph/referenceGraph.css'), '.rg-root .react-flow__edge.rg-edge-quiet').get('opacity'))
    const drawn = (token: string, share: number) => {
      const [red, green, blue, alpha] = colour(root, token)
      return contrast(over([red, green, blue, alpha * share], page), page)
    }
    const plain = drawn('--graph-edge', 1)
    expect(plain).toBeGreaterThan(4)
    expect(drawn('--graph-edge', quietShare)).toBeGreaterThan(1.9)
    expect(drawn('--graph-edge-lit', 1)).toBeGreaterThan(plain * 2)
  })
})

describe('row states can be told apart in every theme', () => {
  const same = (one: Rgba, two: Rgba) => contrast(one, two) < 1.05

  // A selection fill equal to the surface under it once hid the selected agent on light and e-ink (2026-08-23).
  it.each(THEMES)('%s: a selected row stands out from the page, a panel and a popup', theme => {
    const root = rootOf(theme)
    for (const surface of ['--bg', '--bg-secondary', '--surface-elevated']) {
      expect(same(colour(root, '--row-selected-bg'), colour(root, surface)), surface).toBe(false)
    }
  })

  it.each([
    ['--row-selected-inactive-bg', '--row-inactive-outline'],
    ['--row-hover-bg', '--row-hover-outline'],
  ])('%s differs from the page, or %s draws a line instead', (fill, outline) => {
    for (const theme of THEMES) {
      const root = rootOf(theme)
      const page = colour(root, '--bg')
      const flat = same(over(colour(root, fill), page), page)
      expect(root.get(outline) !== 'none', theme).toBe(flat)
    }
  })

  it('--row-selected-bg is painted only by the row look, never without its text colours', () => {
    expect(sources().filter(path => path !== 'styles/rowStates.css' && rules(`src/${path}`).includes('var(--row-selected-bg)'))).toEqual([])
  })
})

describe('copies of the dark page colour', () => {
  it('the first-paint fallback in index.css is the dark --bg', () => {
    const fallback = /background:\s*var\(--bg,\s*(#[0-9a-f]+)\)/i.exec(rules('src/index.css'))?.[1]
    expect(fallback).toBe(rootOf('dark').get('--bg'))
  })
})
