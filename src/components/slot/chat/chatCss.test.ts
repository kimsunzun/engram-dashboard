// What of a table and a formula scrolls (T-339), and the code colours of `chat.css` (ADR-0546): the light palette on light and e-ink, every colour readable (4.5:1) on the code block's surface, plain and
// with the codex tint, and each selector of highlight.js's two GitHub themes coloured as there but for the values `CHANGED` names.

import { describe, expect, it } from 'vitest'

// Reads the css sources with Node fs — the reason and declaration shape are the same as `store/chatStyleStore.test.ts`.
declare function require(id: string): { readFileSync(p: string, enc: string): string }
declare const process: { cwd(): string }

const read = (path: string): string => require('node:fs').readFileSync(`${process.cwd()}/${path}`, 'utf8').replace(/\/\*[\s\S]*?\*\//g, '')
const chat = read('src/components/slot/chat/chat.css')
const theme = read('src/styles/theme.css')
const tint = read('src/components/slot/richBranding.css')

const tokens = (block: string) => new Map([...block.matchAll(/(--code-[\w-]+): (#[0-9a-f]{6});/g)].map(m => [m[1], m[2]]))
const palette = (name: string) => tokens([...chat.matchAll(/([^{}]+)\{([^{}]*)\}/g)].filter(m => m[1].includes(`[data-theme='${name}']`)).map(m => m[2]).join(''))
const surface = (name: string) => new RegExp(`\\[data-theme='${name}'\\][^}]*--surface-elevated: (#[0-9a-f]{6});`).exec(theme)![1]

/** The same surface in a codex panel; e-ink has no tint. */
function tintedSurface(name: string): string {
  if (name === 'e-ink') return surface(name)
  const brand = /--rich-brand: (#[0-9a-f]{6});/.exec(tint)![1]
  const share = Number(/--surface-elevated: color-mix\(in srgb, var\(--rich-brand\) (\d+)%, var\(--rich-base-elevated\)\);/.exec(tint)![1]) / 100
  const channels = (hex: string) => hex.slice(1).match(/../g)!.map(pair => parseInt(pair, 16))
  const base = channels(surface(name))
  return `#${channels(brand).map((v, i) => Math.round(v * share + base[i] * (1 - share)).toString(16).padStart(2, '0')).join('')}`
}

interface Rule {
  selectors: string[]
  body: Map<string, string>
}
const rulesOf = (css: string): Rule[] =>
  [...css.matchAll(/([^{}]+)\{([^{}]*)\}/g)].map(([, selector, body]) => ({
    // Commas inside `:is()` do not part selectors.
    selectors: selector.split(/,(?![^(]*\))/).map(s => s.trim()),
    body: new Map([...body.matchAll(/([\w-]+):\s*([^;]+?)\s*(?:;|$)/g)].map(d => [d[1], d[2]])),
  }))

/** Classes counted, `:is()` by its heaviest argument — all the code rules use. */
const specificity = (selector: string): number => {
  const classes = (s: string) => (s.match(/\.[\w-]+/g) ?? []).length
  const lists = [...selector.matchAll(/:is\(([^)]*)\)/g)].map(m => Math.max(...m[1].split(',').map(classes)))
  return classes(selector.replace(/:is\([^)]*\)/g, '')) + lists.reduce((sum, n) => sum + n, 0)
}
/** What `rules` give `el` itself for `property`; `undefined` = nothing, so it would take its parent's. */
function given(rules: Rule[], el: Element, property: string): string | undefined {
  let best = -1
  let value: string | undefined
  for (const { selectors, body } of rules) {
    if (!body.has(property)) continue
    for (const selector of selectors) {
      if (el.matches(selector) && specificity(selector) >= best) {
        best = specificity(selector)
        value = body.get(property)
      }
    }
  }
  return value
}

/** The values of the shipped themes that ours replace, by our token (`chat.css` says why). */
const CHANGED: Record<string, Record<string, string>> = {
  dark: { '--code-comment': '#8b949e' },
  light: { '--code-builtin': '#e36209', '--code-keyword': '#d73a49', '--code-tag': '#22863a', '--code-comment': '#6a737d', '--code-added': '#22863a' },
}
/** The one selector that also changes its group: a heading, in dark. */
const DARK_HEADING = { selector: '.hljs-section', shipped: '#1f6feb', token: '--code-constant' }

function luminance(hex: string): number {
  const [r, g, b] = hex.slice(1).match(/../g)!.map(pair => {
    const v = parseInt(pair, 16) / 255
    return v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4
  })
  return 0.2126 * r + 0.7152 * g + 0.0722 * b
}
function contrast(one: string, two: string): number {
  const [light, dark] = [luminance(one), luminance(two)].sort((a, b) => b - a)
  return (light + 0.05) / (dark + 0.05)
}

describe('code colours', () => {
  it('light and e-ink share a palette of their own', () => {
    expect(palette('light').size).toBeGreaterThan(10)
    expect([...palette('light').keys()]).toEqual([...palette('dark').keys()])
    expect([...palette('e-ink')]).toEqual([...palette('light')])
    expect(palette('light').get('--code-text')).not.toBe(palette('dark').get('--code-text'))
  })

  it.each(['dark', 'light', 'e-ink'])('%s: every colour is 4.5:1 on the block, plain and codex-tinted, an added or removed line on its own fill', name => {
    const colours = palette(name)
    if (name !== 'e-ink') expect(tintedSurface(name)).not.toBe(surface(name))
    const low = [surface(name), tintedSurface(name)].flatMap(block =>
      [...colours]
        .filter(([token, value]) => !token.endsWith('-bg') && contrast(value, colours.get(`${token}-bg`) ?? block) < 4.5)
        .map(([token, value]) => `${token} on ${block}: ${contrast(value, colours.get(`${token}-bg`) ?? block).toFixed(2)}`),
    )
    expect(low).toEqual([])
  })

  // A part inside a coloured one takes that colour unless a rule of its own resets it, so each selector is tried inside another part:
  //   `${…}` (`.hljs-subst`) in a string was drawn as the string.
  it.each([
    ['dark', 'github-dark.css'],
    ['light', 'github.css'],
  ])('%s: every selector %s styles has its colour, fill and font here, inside another part too', (name, shippedFile) => {
    const shipped = rulesOf(read(`node_modules/highlight.js/styles/${shippedFile}`))
    const ours = rulesOf(chat)
    const colours = palette(name)
    const different: string[] = []
    let coloured = 0
    for (const { selectors, body } of shipped) {
      for (const selector of selectors.filter(s => s.startsWith('.hljs'))) {
        const block = document.createElement('div')
        block.className = 'chat-markdown'
        let el: Element = block.appendChild(document.createElement('pre')).appendChild(document.createElement('code'))
        el.className = 'hljs'
        if (selector !== '.hljs') {
          for (const classes of [/hljs-(string|regexp)/.test(selector) ? '.hljs-keyword' : '.hljs-string', ...selector.split(' ')]) {
            el = el.appendChild(document.createElement('span'))
            el.className = classes.slice(1).split('.').join(' ')
          }
        }
        const note = (property: string, want: string, have: string | undefined) => {
          if (have !== want) different.push(`${selector} { ${property}: ${want} } is ${have}`)
        }
        const colour = body.get('color')
        if (colour !== undefined) {
          coloured += 1
          const token = /^var\((--code-[\w-]+)\)$/.exec(given(ours, el, 'color') ?? '')?.[1] ?? 'its parent’s'
          if (name === 'dark' && selector === DARK_HEADING.selector) {
            expect(colour).toBe(DARK_HEADING.shipped)
            note('color', DARK_HEADING.token, token)
          } else note('color', colour, CHANGED[name][token] ?? colours.get(token) ?? token)
        }
        const fill = body.get('background-color')
        if (fill !== undefined) note('background-color', fill, colours.get(/--code-[\w-]+/.exec(given(ours, el, 'background') ?? '')?.[0] ?? ''))
        for (const property of ['font-style', 'font-weight']) {
          if (body.has(property)) note(property, body.get(property)!, given(ours, el, property))
        }
      }
    }
    expect(different).toEqual([])
    expect(coloured).toBeGreaterThan(35)
    // A changed value that is the shipped one again has no place in the list.
    for (const [token, value] of Object.entries(CHANGED[name])) expect(colours.get(token), token).not.toBe(value)
  })

  it('every rule takes its colour from the palette, and the block itself has no second box inside', () => {
    const rules = [...chat.matchAll(/([^{}]*\.hljs[^{}]*)\{([^{}]*)\}/g)]
    expect(rules.length).toBeGreaterThan(8)
    for (const [, selector, body] of rules) {
      for (const [, value] of body.matchAll(/(?:color|background): ([^;]+);/g)) expect(value, selector).toMatch(/^var\(--code-/)
    }
    const block = document.createElement('div')
    block.innerHTML = '<div class="chat-markdown"><pre><code class="hljs"></code></pre></div>'
    expect(given(rulesOf(chat), block.querySelector('code')!, 'background')).toBeUndefined()
    expect(chat).not.toContain('@import')
  })
})

// T-339. jsdom lays nothing out: which rule each part gets is checked here, that the row then cuts nothing off only in the app.
describe('what is wider than the message row', () => {
  const rules = rulesOf(chat)
  const part = (html: string, selector: string): Element => {
    const root = document.createElement('div')
    root.className = 'chat-markdown'
    root.innerHTML = html
    return root.querySelector(selector)!
  }

  it('a table box and a display formula scroll sideways', () => {
    expect(given(rules, part('<div class="chat-table"></div>', 'div'), 'overflow-x')).toBe('auto')
    expect(given(rules, part('<span class="katex-display"></span>', 'span'), 'overflow-x')).toBe('auto')
  })

  it.each(['th', 'td'])('a %s breaks between words only, its inline code too', tag => {
    const table = `<table><tbody><tr><${tag}><code>a</code></${tag}></tr></tbody></table>`
    expect(given(rules, part(table, tag), 'overflow-wrap')).toBe('normal')
    expect(given(rules, part(table, tag), 'word-break')).toBe('keep-all')
    expect(given(rules, part(table, 'code'), 'word-break')).toBe('inherit')
  })
})
