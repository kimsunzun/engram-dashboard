// What only the stylesheet of the shared parts can hold. Vitest stubs CSS imports and jsdom resolves neither layers nor `var()`, so the files are
//   read from disk and a small cascade (layer, specificity, order, inheritance, `var()`) is worked out on the rendered parts.
import { cleanup, render, screen } from '@testing-library/react'
import { cloneElement, type ReactElement } from 'react'
import { afterEach, describe, expect, it } from 'vitest'

import { Button, IconButton, TextLink } from './Button'
import { Chip } from './Chip'
import { Dialog } from './Dialog'
import { Checkbox, SearchField, SelectButton, TextField } from './Field'
import { PressHoldContext } from './pressHold'
import { PopupFrame } from './PopupSurface'
import { SettingsGroup, SettingsPage, SettingsRow, SettingsTabs } from './SettingsParts'
import { Switch } from './Switch'

// The project has no node types.
declare function require(id: string): { readFileSync(p: string, enc: string): string }
declare const process: { cwd(): string }

const THEMES = ['dark', 'light', 'e-ink']
const read = (path: string) => require('node:fs').readFileSync(`${process.cwd()}/src/${path}`, 'utf8').replace(/\/\*[\s\S]*?\*\//g, '')
const parts = read('components/ui/uiParts.css')
const rows = read('styles/rowStates.css')
const theme = read('styles/theme.css') + read('styles/font.css')

afterEach(() => {
  cleanup()
  delete document.documentElement.dataset.theme
})

// ── the cascade ──────────────────────────────────────────────────────────────

/** Splits at `sep` outside parentheses. */
function split(text: string, sep: string): string[] {
  const out = ['']
  let depth = 0
  for (const c of text) {
    if (c === '(') depth++
    if (c === ')') depth--
    if (c === sep && depth === 0) out.push('')
    else out[out.length - 1] += c
  }
  return out.map(s => s.trim()).filter(Boolean)
}

/** Ids · classes, attributes, pseudo-classes · types, as one number. */
function specificity(selector: string): number {
  let sum = 0
  let rest = ''
  for (let i = 0; i < selector.length; i++) {
    const fn = /^:(is|not|where)\(/.exec(selector.slice(i))
    if (!fn) {
      rest += selector[i]
      continue
    }
    const start = i + fn[0].length
    let end = start
    for (let depth = 1; depth > 0; end++) depth += selector[end] === '(' ? 1 : selector[end] === ')' ? -1 : 0
    if (fn[1] !== 'where') sum += Math.max(...split(selector.slice(start, end - 1), ',').map(specificity))
    i = end - 1
  }
  const mid = rest.match(/\.[\w-]+|\[[^\]]*\]|(?<!:):(?!:)[\w-]+/g)?.length ?? 0
  const types = rest.replace(/\[[^\]]*\]|[.:#]+[\w-]+/g, ' ').match(/[a-z][\w-]*/g)?.length ?? 0
  return sum + mid * 100 + types + (rest.includes('::') ? 1 : 0)
}

interface Decl {
  selector: string
  pseudo: string
  rank: number
  prop: string
  value: string
}

const LOOKS = Object.fromEntries([...rows.matchAll(/@utility ([\w-]+) \{([^{}]*)/g)].map(m => [m[1], m[2]]))

/** `layer`: 0 = under the parts, 1 = the parts, 2 = unlayered, over every layer. */
function decls(css: string, layer: number, from: number): Decl[] {
  const out: Decl[] = []
  for (const [, selectors, body] of css.matchAll(/([^{};]+)\{([^{}]*)\}/g)) {
    // A nested rule (`&…`) belongs to a look no part uses.
    if (/^[@&]/.test(selectors.trim())) continue
    const expanded = body.replace(/@apply ([\w-]+);/g, (_, look: string) => LOOKS[look])
    for (const raw of split(selectors, ',')) {
      const [, base, pseudo = ''] = /^(.*?)(::[\w-]+)?$/s.exec(raw)!
      // The states jsdom cannot be put in are attributes here.
      const selector = base.replace(/:hover/g, '[data-t-hover]').replace(/:focus-visible|:focus(?![\w-])/g, '[data-t-focus]')
      for (const line of split(expanded, ';')) {
        const at = line.indexOf(':')
        const prop = line.slice(0, at).trim()
        const value = line.slice(at + 1).trim()
        const add = (p: string, v: string) => out.push({ selector, pseudo, rank: layer * 1e9 + specificity(raw) * 1e5 + from + out.length, prop: p, value: v })
        add(prop, value)
        const line3 = /^(border|outline)$/.test(prop) && /^\S+ (solid|dashed) (.+)$/.exec(value)
        if (line3) add(`${prop}-color`, line3[2])
      }
    }
  }
  return out
}

const base = /@layer base \{([\s\S]*?\})\s*\}/.exec(rows)![1]
const plainRows = rows.replace(/@layer base \{[\s\S]*?\}\s*\}/, '')
const partRules = parts.replace(/@layer [^{;]*;|@reference [^;]*;/g, '').replace(/@layer components \{/, '')
const ALL: Decl[] = [...decls(theme, 2, 0), ...decls(plainRows, 2, 2e4), ...decls(base, 0, 0), ...decls(partRules, 1, 0)]

/** The value `el` has for `prop`, with every `var()` resolved where it is declared. */
function value(el: Element, prop: string, pseudo = ''): string | undefined {
  const own = ALL.filter(d => d.prop === prop && d.pseudo === pseudo && el.matches(d.selector)).sort((a, b) => b.rank - a.rank)[0]
  if (!own) {
    if (pseudo) return prop.startsWith('--') || prop === 'color' ? value(el, prop) : undefined
    return (prop.startsWith('--') || prop === 'color') && el.parentElement ? value(el.parentElement, prop) : undefined
  }
  if (own.value === 'inherit' || own.value === 'transparent') return own.value
  let text = own.value
  for (let m = /var\((--[\w-]+)(?:, (var\(--[\w-]+\)|[^()]*))?\)/.exec(text); m; m = /var\((--[\w-]+)(?:, (var\(--[\w-]+\)|[^()]*))?\)/.exec(text)) {
    text = text.replace(m[0], value(el, m[1]) ?? m[2] ?? 'unset')
  }
  // A custom property keeps the word; it means the colour of the element that uses it.
  if (prop !== 'color' && !prop.startsWith('--')) text = text.replace(/currentcolor/gi, () => value(el, 'color') ?? '')
  return text.replace(/#([0-9a-f])([0-9a-f])([0-9a-f])(?![0-9a-f])/gi, '#$1$1$2$2$3$3').toLowerCase()
}

/** The plain colours in a value, in order. */
const colours = (text: string | undefined) => text?.match(/#[0-9a-f]{6}/g) ?? []

/** Renders `node` on the page or in a selected row of `theme`, and gives the part and the colour it sits on. */
function draw(name: string, node: ReactElement, inRow = false): { el: HTMLElement; surface: string } {
  document.documentElement.dataset.theme = name
  const { container } = render(<div className={inRow ? 'row-selected' : undefined}>{node}</div>)
  const host = container.firstElementChild!
  const el = host.querySelector<HTMLElement>('button, input')!
  return { el, surface: value(host, inRow ? 'background' : '--bg')! }
}

const KINDS = (['ordinary', 'main'] as const).flatMap(kind => [false, true].flatMap(danger => [false, true].map(small => ({ kind, danger, small }))))
const look = (el: Element, pseudo = '') => ['background', 'border-color', 'color', 'opacity', 'border-style', 'font-style'].map(p => value(el, p, pseudo))

describe('uiParts.css', () => {
  it.each(THEMES)('every token it uses without a fallback is defined in %s', name => {
    const known = new Set(ALL.filter(d => d.selector === ':root' || d.selector === `:root[data-theme='${name}']`).map(d => d.prop))
    const used = [...parts.matchAll(/var\((--[\w-]+)\)/g)].map(m => m[1]).filter(token => !token.startsWith('--ui-'))
    expect(used.length).toBeGreaterThan(20)
    expect([...new Set(used)].filter(token => !known.has(token))).toEqual([])
  })

  // An unlayered rule would beat a caller's Tailwind class; a components layer first named after Tailwind's base would lose to its button reset.
  it('sits whole in the components layer, whose place it states first', () => {
    const [order, ...rest] = parts.trim().split(/\r?\n/)
    expect(order).toBe('@layer theme, base, components, utilities;')
    const body = rest.join('\n').replace(/@reference [^;]*;/, '').trim()
    expect(body.startsWith('@layer components {')).toBe(true)
    let depth = 0
    const closed = [...body].findIndex(c => (c === '{' ? (depth++, false) : c === '}' && --depth === 0))
    expect(closed).toBe(body.length - 1)
  })

  it('has no colour of its own', () => {
    expect(parts.match(/#[0-9a-f]{3,8}\b|\brgba?\(|\bhsla?\(/gi)).toBeNull()
  })

  it('an unavailable control has the arrow pointer (R16)', () => {
    expect(parts).not.toContain('not-allowed')
    expect(value(draw('dark', <Button disabled>Off</Button>).el, 'cursor')).toBe('default')
  })
})

// Korean has a space to break at; without `keep-all` a line ends inside a word.
describe('where a line breaks', () => {
  it('between words in a popup and a dialog as on a settings page; a path in the facts of a dialog anywhere', () => {
    const { container } = render(
      <>
        <SettingsPage>{null}</SettingsPage>
        <PopupFrame />
        <div className="ui-dialog-block" />
      </>,
    )
    const breaks = [...container.children].map(el => [value(el, 'word-break'), value(el, 'overflow-wrap')])
    expect(breaks).toEqual([
      ['keep-all', 'break-word'],
      ['keep-all', 'break-word'],
      [undefined, 'anywhere'],
    ])
    render(
      <Dialog testId="d" title="title" onBack="must-answer" actions={null}>
        body
      </Dialog>,
    )
    const { wordBreak, overflowWrap } = screen.getByRole('dialog').style
    expect([wordBreak, overflowWrap]).toEqual(['keep-all', 'break-word'])
  })
})

describe('Button — fill and state', () => {
  // R34: decided by the surface, so no caller can forget it.
  it.each([
    ['dialog', <div role="dialog" />, '-raised'],
    ['alertdialog', <div role="alertdialog" />, '-raised'],
    ['popup', <PopupFrame />, '-raised'],
    ['settings card', <SettingsGroup>{null}</SettingsGroup>, ''],
  ])('on a %s: the raised fill in a dialog or popup, the ordinary one elsewhere', (_what, surface, raised) => {
    const { el } = draw('dark', cloneElement(surface, {}, <Button>Cancel</Button>))
    expect(value(el, 'background')).toBe(value(el, `--button-bg${raised}`))
    expect(value(el, 'border-color')).toBe(value(el, `--button-border${raised}`))
  })

  it.each(THEMES.flatMap(name => KINDS.map(k => ({ name, ...k }))))(
    '$name, $kind, danger $danger, small $small: disabled looks like any disabled button; busy and held keep its own look',
    ({ name, ...kind }) => {
      const drawn = (node: ReactElement) => {
        const { el } = draw(name, node)
        return look(el)
      }
      const enabled = drawn(<Button {...kind}>Go</Button>)
      const off = drawn(
        <Button {...kind} disabled>
          Go
        </Button>,
      )
      expect(off).toEqual(drawn(<Button disabled>Go</Button>))
      expect(off).not.toEqual(enabled)
      if (name === 'e-ink') return
      const busy = drawn(
        <Button {...kind} busy>
          Go
        </Button>,
      )
      const held = drawn(
        <PressHoldContext value>
          <Button {...kind}>Go</Button>
        </PressHoldContext>,
      )
      expect(busy.slice(0, 3)).toEqual(enabled.slice(0, 3))
      expect(held.slice(0, 3)).toEqual(enabled.slice(0, 3))
      expect(busy[3]).toBe('0.65')
    },
  )
})

// ADR-0606
describe('the least height of a settings row', () => {
  const field = { label: 'Port', help: '1 to 65535', input: () => <TextField /> }
  it.each<[string, ReactElement, string]>([
    ['with a description', <SettingsRow name="Name" description="Shown to other PCs" />, '64px'],
    ['with a description that is empty now', <SettingsRow name="Name" description="" />, '64px'],
    ['with a field', <SettingsRow name="Name" field={field} />, '64px'],
    ['without a description', <SettingsRow name="Name" />, '48px'],
    ['with null for a description', <SettingsRow name="Name" description={null} />, '48px'],
    ['with false for a description', <SettingsRow name="Name" description={false} />, '48px'],
  ])('%s', (_what, row, height) => {
    const el = render(row).container.firstElementChild!
    expect([value(el, 'min-height'), value(el, 'box-sizing'), value(el, 'height')]).toEqual([height, 'border-box', undefined])
  })

  it('is not set again for a finger', () => {
    expect(read('device/touch.css')).not.toContain('.ui-settings-row')
  })

  it('a control stands in the middle of its row', () => {
    expect(value(render(<SettingsRow name="Name" />).container.firstElementChild!, 'align-items')).toBe('center')
  })

  // jsdom lays nothing out: what keeps the two on one line at every width.
  it('a field takes the rest of its line, or the width it is given', () => {
    const box = (width?: number) => render(<SettingsRow name="Name" field={{ ...field, width }} />).container.querySelector<HTMLElement>('.ui-settings-field-input')!
    const [wide, short] = [box(), box(120)]
    expect([value(wide, 'flex'), wide.style.flex]).toEqual(['1 1 200px', ''])
    expect(short.style.flex).toBe('0 1 120px')
  })

  it('in a row with a field the control stands on the first line of the name, which never wraps it under and is theirs alone', () => {
    const { container } = render(<SettingsRow name="Name" description="On other networks" error="Not set" control={<Switch checked aria-label="a" onChange={() => {}} />} field={field} />)
    const at = (selector: string) => container.querySelector(selector)!
    const [name, control] = [at('.ui-settings-name'), at('.ui-settings-control')]
    const line = name.parentElement!
    expect([...line.children]).toEqual([name, control])
    expect([value(line, 'display'), value(line, 'flex-wrap') ?? 'nowrap', value(line, 'align-items')]).toEqual(['flex', 'nowrap', 'flex-start'])
    // A long name gives way, not the control.
    expect([value(name, 'min-width'), value(control, 'flex')]).toEqual(['0', 'none'])
    // The rest stands in the block around that line, not beside the control.
    const rest = ['.ui-settings-description', '.ui-settings-field', '.ui-settings-error'].map(at)
    expect(rest.map(el => el.parentElement)).toEqual(rest.map(() => line.parentElement))
    expect(value(line.parentElement!, 'display')).toBeUndefined()
  })
})

describe('a settings group that is off', () => {
  it.each(THEMES)('%s: its words look like its controls; its title, its note and an error do not', name => {
    document.documentElement.dataset.theme = name
    const texts = (off: boolean) => {
      cleanup()
      const { container } = render(
        <SettingsGroup title="Other PCs" note="They connect when you turn it on." off={off}>
          <SettingsRow
            name="laptop"
            description="Connected"
            error="No answer."
            field={{
              label: 'Server address',
              help: 'Leave empty to use the default.',
              error: 'Enter an address.',
              testId: 'field',
              input: () => <TextField label="Port" help="1 to 65535" />,
            }}
          />
        </SettingsGroup>,
      )
      const drawn = (selector: string) => {
        const el = container.querySelector(selector)!
        return [value(el, 'color'), value(el, 'font-style'), value(el, 'opacity')]
      }
      return {
        words: ['.ui-settings-name', '.ui-settings-description', '[data-testid="field-help"]', '.ui-settings-field-label', '.ui-field-label', '.ui-field-help'].map(drawn),
        control: drawn('input'),
        rest: ['h3', '.ui-settings-note', '.ui-settings-error', '[data-testid="field-error"]'].map(drawn),
      }
    }
    const on = texts(false)
    const off = texts(true)
    // e-ink says it in italics alone, and an unavailable field's opacity is written out there.
    const look = ([color, style]: (string | undefined)[]) => [color, style]
    expect(off.words.map(look)).toEqual(off.words.map(() => look(off.control)))
    off.words.forEach((word, i) => expect(word).not.toEqual(on.words[i]))
    if (name === 'e-ink') expect(off.words.map(([, style, opacity]) => [style, opacity ?? '1'])).toEqual(off.words.map(() => ['italic', '1']))
    expect(off.rest).toEqual(on.rest)
  })
})

describe('Chip — on and off', () => {
  it.each(THEMES)('%s: a disabled chip that is on looks neither enabled nor off, and its text shows on its fill', name => {
    const { el: on } = draw(name, <Chip onClick={() => {}} selected>all</Chip>)
    const { el: off } = draw(name, <Chip onClick={() => {}} disabled>all</Chip>)
    const { el } = draw(name, <Chip onClick={() => {}} selected disabled>all</Chip>)
    expect(value(el, 'background')).toBe(value(on, 'background'))
    expect(value(el, 'background')).not.toBe(value(off, 'background'))
    expect(look(el)).not.toEqual(look(on))
    expect(value(el, 'color')).not.toBe(value(el, 'background'))
  })
})

const nothing = () => {}
const PRESSABLE: [string, ReactElement][] = [
  ['ordinary button', <Button>a</Button>],
  ['main button', <Button kind="main">a</Button>],
  ['red main button', <Button kind="main" danger>a</Button>],
  ['icon button', <IconButton label="a">x</IconButton>],
  ['link', <TextLink>a</TextLink>],
  ['chip', <Chip onClick={nothing}>a</Chip>],
  ['chip that is on', <Chip onClick={nothing} selected>a</Chip>],
  ['switch', <Switch checked aria-label="a" onChange={nothing} />],
  ['checkbox', <Checkbox checked onChange={nothing} />],
  ['field', <TextField aria-label="a" />],
  ['search field', <SearchField label="a" value="" onChange={nothing} />],
  ['select button', <SelectButton open={false}>a</SelectButton>],
]

describe('e-ink — black and white only', () => {
  it.each(PRESSABLE.flatMap(([what, node]) => [false, true].map(inRow => ({ what, node, inRow }))))(
    'the focus shows on a $what (in a selected row: $inRow)',
    ({ node, inRow }) => {
      const { el, surface } = draw('e-ink', node, inRow)
      // The lines outside the part that show on the surface: the outline and the rings, with their widths.
      const lines = () =>
        [value(el, 'outline') === 'none' ? '' : `${value(el, 'outline') ?? ''} ${value(el, 'outline-color') ?? ''}`, ...(value(el, 'box-shadow') ?? '').split(',')]
          .map(line => line.trim())
          .filter(line => colours(line).slice(-1).some(c => c !== surface))
      const before = lines()
      el.setAttribute('data-t-focus', '')
      // New ones: a main button, a switch and a checkbox have a line without the focus too.
      expect(lines().filter(line => !before.includes(line))).not.toEqual([])
    },
  )

  it('the focus shows on a settings tab, selected or not', () => {
    for (const selected of ['a', 'b']) {
      const { el } = draw(
        'e-ink',
        <SettingsTabs label="s" tabs={[{ id: 'a', title: 'A' }]} selected={selected} onSelect={nothing} tabId={id => id} panelId="p" />,
      )
      el.setAttribute('data-t-focus', '')
      // Wholly inside the tab, with some of its fill left around the ring.
      expect(parseInt(value(el, 'outline-offset')!) + parseInt(value(el, 'outline')!)).toBeLessThan(0)
      const fill = value(el, 'background')
      expect(value(el, 'outline-color'), selected).not.toBe(fill === 'transparent' ? value(el, '--bg') : fill)
    }
  })

  it.each([
    ['main button', <Button kind="main">a</Button>],
    ['red main button', <Button kind="main" danger>a</Button>],
    ['checked box', <Checkbox checked onChange={nothing} />],
    ['switch that is on', <Switch checked aria-label="a" onChange={nothing} />],
  ])('a %s keeps an edge on a selected row', (_what, node) => {
    const { el, surface } = draw('e-ink', node, true)
    expect(value(el, 'background')).toBe(surface)
    expect(colours(value(el, 'box-shadow')).some(c => c !== surface)).toBe(true)
  })

  // What the eye gets: a border only where it has a colour, italic only where the part draws text of its own.
  const seen = (el: Element, text: boolean) => {
    const edge = value(el, 'border-color')
    return [
      value(el, 'background'),
      value(el, 'opacity') ?? '1',
      value(el, 'color'),
      edge === undefined || edge === 'transparent' ? 'no line' : `${value(el, 'border-style') ?? 'solid'} ${edge}`,
      text ? (value(el, 'font-style') ?? 'normal') : '',
    ]
  }
  it.each(
    PRESSABLE.flatMap(([what, node]) => [false, true].map(inRow => ({ what, node, inRow, text: !['icon button', 'switch', 'checkbox'].includes(what) }))),
  )('an unavailable $what does not look available (in a selected row: $inRow)', ({ node, inRow, text }) => {
    const off = seen(draw('e-ink', cloneElement(node, { disabled: true } as object), inRow).el, text)
    expect(off).not.toEqual(seen(draw('e-ink', node, inRow).el, text))
  })

  it('nor does an unavailable settings tab', () => {
    const tab = (disabled: boolean) =>
      seen(
        draw(
          'e-ink',
          <SettingsTabs label="s" tabs={[{ id: 'a', title: 'A', disabled }]} selected={undefined} onSelect={nothing} tabId={id => id} panelId="p" />,
        ).el,
        true,
      )
    expect(tab(true)).not.toEqual(tab(false))
  })

  it.each([false, true])('a switch and a checkbox tell on from off (in a selected row: %s)', inRow => {
    const parts = (on: boolean) => [
      draw('e-ink', <Switch checked={on} aria-label="a" onChange={nothing} />, inRow).el,
      draw('e-ink', <Checkbox checked={on} onChange={nothing} />, inRow).el,
    ]
    const [on, off] = [parts(true), parts(false)]
    on.forEach((el, i) => expect(value(el, 'background')).not.toBe(value(off[i], 'background')))
    expect(value(on[0], 'background', '::after')).not.toBe(value(on[0], 'background'))
    expect(value(off[0], 'background', '::after')).not.toBe(value(off[0], 'background'))
    expect(value(on[1], 'border-color', '::after')).not.toBe(value(on[1], 'background'))
  })

  it.each([
    ['icon button', <IconButton label="a">x</IconButton>, true],
    ['chip', <Chip onClick={nothing}>a</Chip>, true],
    ['chip that is on', <Chip onClick={nothing} selected>a</Chip>, true],
    ['settings tab', <SettingsTabs label="s" tabs={[{ id: 'a', title: 'A' }]} selected={undefined} onSelect={nothing} tabId={id => id} panelId="p" />, false],
  ] as const)('a hovered %s, or one whose menu is open, has a line inside it', (_what, node, opens) => {
    const { el } = draw('e-ink', node)
    const fill = () => (value(el, 'background') === 'transparent' ? value(el, '--bg') : value(el, 'background'))
    expect(value(el, 'outline')).toBeUndefined()
    el.setAttribute('data-t-hover', '')
    expect(colours(value(el, 'outline')).some(c => c !== fill())).toBe(true)
    el.removeAttribute('data-t-hover')
    if (!opens) return
    el.setAttribute('aria-expanded', 'true')
    expect(colours(value(el, 'outline')).some(c => c !== fill())).toBe(true)
  })
})
