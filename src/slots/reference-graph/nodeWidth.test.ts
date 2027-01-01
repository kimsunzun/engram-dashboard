// ADR-0609: what a node needs for its texts, against the stylesheet it is drawn with.

import { afterEach, describe, expect, it, vi } from 'vitest'

import type { NodeText } from './nodeText'
import { canvasTextWidth, fullNodeWidth } from './nodeWidth'

// Read from disk: vitest gives an imported stylesheet as '' (`css.include` in vitest.config.ts).
declare function require(id: string): { readFileSync(p: string, enc: string): string }
declare const process: { cwd(): string }
const read = (path: string) => require('node:fs').readFileSync(`${process.cwd()}/src/${path}`, 'utf8').replace(/\/\*[\s\S]*?\*\//g, '')
const CSS = read('slots/reference-graph/referenceGraph.css')

/** The value of `property` in the rule of exactly `selector`. */
function css(selector: string, property: string): string | undefined {
  for (const [, selectors, body] of CSS.matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
    if (selectors.trim() !== selector) continue
    for (const decl of body.split(';')) {
      const at = decl.indexOf(':')
      if (decl.slice(0, at).trim() === property) return decl.slice(at + 1).trim()
    }
  }
  return undefined
}

const text = (more: Partial<NodeText>): NodeText => ({ kindLabel: '', extra: null, mountDown: false, name: '', ...more })
const none = () => 0
/** What a node needs with no text in it: its padding and its border. */
const EMPTY = fullNodeWidth(text({}), none)
/** 10 px for each character. */
const tens = (s: string) => s.length * 10

afterEach(() => {
  vi.restoreAllMocks()
})

describe('fullNodeWidth', () => {
  it('is the wider of the two lines', () => {
    expect(fullNodeWidth(text({ kindLabel: 'Skill', name: 'a-long-name' }), tens) - EMPTY).toBeCloseTo(110)
    // Five letters, each with the letter-spacing after it.
    expect(fullNodeWidth(text({ kindLabel: 'Skill', name: 's1' }), tens) - EMPTY).toBeCloseTo(50 + 5 * 0.6)
  })

  it('counts what stands at the right of the kind, and the gap before it', () => {
    expect(fullNodeWidth(text({ kindLabel: 'Skill', extra: 'library', name: 's1' }), tens) - EMPTY).toBeCloseTo(50 + 5 * 0.6 + 6 + 70)
  })

  it('measures each text in the size, weight and case it is drawn in', () => {
    const measured: [string, number, number][] = []
    const spy = (s: string, size: number, weight: number) => {
      measured.push([s, size, weight])
      return 0
    }
    fullNodeWidth(text({ kindLabel: 'Skill', extra: 'lib', name: 's1' }), spy)
    fullNodeWidth(text({ kindLabel: 'Skill', extra: 'Mount missing', mountDown: true, name: 's1' }), spy)
    const headPx = parseFloat(css('.rg-head', 'font-size')!)
    const namePx = parseFloat(css('.rg-name', 'font-size')!)
    expect([css('.rg-head', 'text-transform'), css('.rg-head-extra', 'text-transform')]).toEqual(['uppercase', 'none'])
    expect(css('.rg-name', 'font-weight'), 'the normal weight').toBeUndefined()
    const kind = ['SKILL', headPx, Number(css('.rg-head', 'font-weight'))]
    const name = ['s1', namePx, 400]
    expect(measured).toEqual([
      kind,
      ['lib', headPx, Number(css('.rg-head-extra', 'font-weight'))],
      name,
      kind,
      ['Mount missing', headPx, Number(css('.rg-head-extra[data-mount-state]', 'font-weight'))],
      name,
    ])
  })

  it('has the letter-spacing, the gap and the padding of the stylesheet', () => {
    expect(fullNodeWidth(text({ kindLabel: 'Skill' }), none) - EMPTY).toBeCloseTo(5 * parseFloat(css('.rg-head', 'letter-spacing')!) * parseFloat(css('.rg-head', 'font-size')!))
    expect(css('.rg-head', 'letter-spacing')).toMatch(/em$/)
    expect(css('.rg-head-extra', 'letter-spacing')).toBe('0')
    expect(fullNodeWidth(text({ extra: '' }), none) - EMPTY).toBeCloseTo(parseFloat(css('.rg-head', 'gap')!))
    const [, right, , left] = css('.rg-node', 'padding')!.split(' ').map(parseFloat)
    expect(EMPTY - left - right).toBeGreaterThan(0)
  })

  it('leaves room for the widest border a node gets in any theme', () => {
    const rings = [...read('styles/theme.css').matchAll(/--graph-ring-width:\s*([\d.]+)px/g)].map(m => Number(m[1]))
    expect(rings).toHaveLength(3)
    const drawn = [...CSS.matchAll(/\.rg-node[^{}]*\{[^{}]*?border:\s*([\d.]+)px/g)].map(m => Number(m[1]))
    expect(drawn).toContain(1.5)
    const [, right, , left] = css('.rg-node', 'padding')!.split(' ').map(parseFloat)
    const room = EMPTY - left - right
    const widest = 2 * Math.max(...rings, ...drawn)
    expect(room).toBeGreaterThan(widest)
    expect(room, 'and next to nothing more').toBeLessThan(widest + 1)
  })

  it('the stylesheet gives a node no width of its own', () => {
    expect(css('.rg-node', 'width')).toBe('100%')
    expect(css('.rg-node', 'box-sizing')).toBe('border-box')
  })
})

describe('canvasTextWidth', () => {
  it('measures with the font family of the element it is given', () => {
    const fonts: string[] = []
    const ctx = {
      font: '',
      measureText(s: string) {
        fonts.push(this.font)
        return { width: s.length }
      },
    }
    vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue(ctx as unknown as null)
    const el = document.createElement('div')
    el.style.fontFamily = 'Testface'
    document.body.append(el)
    try {
      const width = canvasTextWidth(el)
      expect([width('abc', 10, 600), width('ab', 12.5, 400)]).toEqual([3, 2])
      expect(fonts).toEqual(['600 10px Testface', '400 12.5px Testface'])
    } finally {
      el.remove()
    }
  })

  it('without a canvas it does not throw: every text counts as too wide, and it says so', () => {
    vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue(null)
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    expect(fullNodeWidth(text({ name: 'a' }), canvasTextWidth(document.body))).toBe(Infinity)
    expect(warn).toHaveBeenCalledTimes(1)
  })
})
