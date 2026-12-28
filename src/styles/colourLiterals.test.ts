// A colour is written once, in the palette block of its theme (theme.css); what else holds one is named here with its reason. So a grey typed
// into a part, which would keep the old tone when the palette changes, fails.
// Colour names count as whole words anywhere in the code, so an ordinary word that is one (tan, snow, gold) fails too: say it otherwise. The UI
// texts (src/i18n) are left out of that for this reason.
// Not seen: CSS system colours (Canvas, Highlight), which are ordinary words here; eight-digit 0x numbers, which are masks as a rule; a colour put
// together at run time; and what follows a `//` in a string.

import { describe, expect, it } from 'vitest'

import { THEME_NAMES } from '../store/themeStore'
import { rules, sources } from './testing/sources'

/** Every named colour of CSS Color 4. */
const NAMES = `
  aliceblue antiquewhite aqua aquamarine azure beige bisque black blanchedalmond blue blueviolet brown burlywood cadetblue chartreuse chocolate coral
  cornflowerblue cornsilk crimson cyan darkblue darkcyan darkgoldenrod darkgray darkgreen darkgrey darkkhaki darkmagenta darkolivegreen darkorange
  darkorchid darkred darksalmon darkseagreen darkslateblue darkslategray darkslategrey darkturquoise darkviolet deeppink deepskyblue dimgray dimgrey
  dodgerblue firebrick floralwhite forestgreen fuchsia gainsboro ghostwhite gold goldenrod gray green greenyellow grey honeydew hotpink indianred indigo
  ivory khaki lavender lavenderblush lawngreen lemonchiffon lightblue lightcoral lightcyan lightgoldenrodyellow lightgray lightgreen lightgrey lightpink
  lightsalmon lightseagreen lightskyblue lightslategray lightslategrey lightsteelblue lightyellow lime limegreen linen magenta maroon mediumaquamarine
  mediumblue mediumorchid mediumpurple mediumseagreen mediumslateblue mediumspringgreen mediumturquoise mediumvioletred midnightblue mintcream mistyrose
  moccasin navajowhite navy oldlace olive olivedrab orange orangered orchid palegoldenrod palegreen paleturquoise palevioletred papayawhip peachpuff
  peru pink plum powderblue purple rebeccapurple red rosybrown royalblue saddlebrown salmon sandybrown seagreen seashell sienna silver skyblue slateblue
  slategray slategrey snow springgreen steelblue tan teal thistle tomato turquoise violet wheat white whitesmoke yellow yellowgreen
`.trim().split(/\s+/).join('|')
/** Tailwind's own families, from the version installed. */
const FAMILIES = [...new Set([...rules('node_modules/tailwindcss/theme.css').matchAll(/--color-([a-z]+)-\d+:/g)].map(m => m[1]))].join('|')

const VALUE = '#[0-9a-f]{3,8}(?![\\w-])|(?<![\\w-])(?:rgba?|hsla?|hwb|lab|lch|oklab|oklch|color)\\(|(?<!\\w)0x[0-9a-f]{6}(?!\\w)'
/** Whatever its prefix, so also a side, a variant or `@apply`. */
const UTILITY = `[\\w-]*\\w-(?:white|black|(?:${FAMILIES})-\\d{2,3})(?![\\w-])`
const NAME = `(?<![\\w-])(?:${NAMES})(?![\\w-])`
const coloursIn = (text: string, names = true): string[] => text.match(new RegExp(names ? `${VALUE}|${UTILITY}|${NAME}` : `${VALUE}|${UTILITY}`, 'gi')) ?? []

const PALETTE = /:root\[data-theme='([\w-]+)'\]\s*\{\s*(--bg:[^}]*)\}/g
const theme = rules('src/styles/theme.css')
const palettes = [...theme.matchAll(PALETTE)].map(m => ({ name: m[1], tokens: [...m[2].matchAll(/(--[\w-]+)\s*:/g)].map(t => t[1]) }))

const TOKENS_WITH_A_COLOUR: [token: RegExp, why: string][] = [
  [/^--vendor-/, 'the marks of the harness vendors'],
  [/^--graph-kind-/, 'seven hues that tell the node kinds apart'],
  [/^--caption-close-hover-/, "Windows' close button: its red and the glyph on it"],
  [/^--(?:dialog|menu|card|graph-node)-shadow(?![\w-])/, 'shadows, not a surface or a line'],
]

const FILES_WITH_A_COLOUR: [file: string, what: RegExp, why: string][] = [
  ['components/slot/chat/chat.css', /--code-[\w-]+: #[0-9a-f]{6};/g, 'the code colours (`chatCss.test.ts`)'],
  ['components/slot/richBranding.css', /--rich-brand: #[0-9a-f]{6};/g, 'the mark colour of a harness, as a tint'],
  ['harness-display/ClaudeMascot.tsx', /MASCOT_COLOR = '#[0-9a-f]{6}'/g, 'the mark of a harness'],
  ['harness-display/CodexMascot.tsx', /MASCOT_COLOR = '#[0-9a-f]{6}'/g, 'the mark of a harness'],
  ['components/slot/TerminalSlot.tsx', /(?:TERMINAL_(?:BACK|FORE)GROUND =|cursor:) '#[0-9a-f]{6}'/g, 'the terminal paints on a canvas and is dark in every theme (`TerminalSlot.test.tsx`)'],
  ['index.css', /var\(--bg, #[0-9a-f]{6}\)/g, 'the first paint, before a theme is set (`contrast.test.ts`)'],
  ['index.css', /var\(--scrollbar-thumb, rgba\([^)]*\)\)/g, 'the same for the scrollbar; no test holds it to the palette'],
  ['components/ui/scroll-area.css', /var\(--scrollbar-thumb, rgba\([^)]*\)\)/g, 'the same'],
]

/** The declarations, and any other piece, of `css` that hold a colour outside the palettes and the named tokens. */
const strayIn = (css: string): string[] =>
  css
    .replace(PALETTE, '')
    .split(/[;{}]/)
    .map(piece => piece.trim())
    .filter(piece => coloursIn(piece).length > 0 && !TOKENS_WITH_A_COLOUR.some(([token]) => token.test(piece)))

describe('what counts as a colour', () => {
  // In two parts, or Tailwind would find the class here and ship it.
  const utilities = [
    ['bg', '[gray]'], ['bg', 'black'], ['border-t', 'white'], ['border-x', 'black'], ['placeholder', 'black'], ['accent', 'white'], ['inset-shadow', 'black'],
    ['hover:text', 'white/50'], ['@apply bg', 'black;'], ['bg', 'stone-800'], ['text', 'teal-400'], ['ring', 'red-500'], ['fill', 'blue-500'], ['bg', '[#222]'],
  ].map(parts => parts.join('-'))

  it.each([
    ...utilities,
    '#1f1f1f', '#000a', 'rgb(0 0 0 / 0.5)', 'rgba(', 'hsl(', 'oklch(', '0x1f1f1f', 'color: white', "'gray'", "'1px solid gray'", "'linear-gradient(white, black)'", '`white`',
    "'rebeccapurple'", "{ color: 'WhiteSmoke' }",
  ])('%s does', text => {
    expect(coloursIn(text)).not.toEqual([])
  })

  it.each([
    'white-space: nowrap', 'var(--grey-bar)', 'color-mix(in srgb, var(--text) 8%, transparent)', 'currentColor', '#root', '0xffffffff', '0xff', 'bg-background', 'duration-200',
    'border-t', 'blackout', 'rendered',
  ])('%s does not', text => {
    expect(coloursIn(text)).toEqual([])
  })

  it('in theme.css, in a token or in a plain declaration', () => {
    const more = (css: string) => strayIn(`${theme}\n${css}`)
    expect(more('.x { background: #222222; }')).toEqual(['background: #222222'])
    expect(more(':root { --button-bg: #222222; --x: 1px solid gray }')).toEqual(['--button-bg: #222222', '--x: 1px solid gray'])
    expect(more('.x { --vendor-x: #222222; background: var(--bg) }')).toEqual([])
  })
})

describe('the palette', () => {
  it('is one block per theme, with the same names in each', () => {
    expect(palettes.map(p => p.name).sort()).toEqual([...THEME_NAMES].sort())
    for (const { name, tokens } of palettes) expect([...tokens].sort(), name).toEqual([...palettes[0].tokens].sort())
  })

  it('has every colour of theme.css but the named ones', () => {
    expect(strayIn(theme)).toEqual([])
    const declarations = theme.split(/[;{}]/).map(piece => piece.trim())
    for (const [token] of TOKENS_WITH_A_COLOUR) {
      expect(declarations.some(d => token.test(d) && coloursIn(d).length > 0), `${token} excuses nothing`).toBe(true)
    }
  })
})

describe('the other sources', () => {
  // src/lab is not shipped.
  it('write no colour but the named ones', () => {
    const found = sources()
      .filter(path => path !== 'styles/theme.css' && !path.startsWith('lab/'))
      .flatMap(path => {
        const text = path.endsWith('.css') ? rules(`src/${path}`) : rules(`src/${path}`).replace(/(?<!:)\/\/.*/g, '')
        const own = FILES_WITH_A_COLOUR.filter(([file]) => file === path).reduce((left, [, what]) => left.replace(what, ''), text)
        return coloursIn(own, !path.startsWith('i18n/')).map(colour => `${path}: ${colour}`)
      })
    expect(found).toEqual([])
    for (const [file, what] of FILES_WITH_A_COLOUR) expect(rules(`src/${file}`).match(what), `${file}: ${what} excuses nothing`).not.toBeNull()
  })
})
