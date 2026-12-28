// A colour is written once, in the palette block of its theme (theme.css); what else holds one is named here with its reason. So a grey typed
// into a part, which would keep the old tone when the palette changes, fails.

import { describe, expect, it } from 'vitest'

import { THEME_NAMES } from '../store/themeStore'
import { rules, sources } from './testing/sources'

const NAMES = 'white|black|silver|red|green|blue|yellow|orange|purple|pink|brown|teal|navy|gold|\\w*gr[ae]y'
const VALUE = `#[0-9a-f]{3,8}(?![\\w-])|(?<![\\w-])(?:rgba?|hsla?|hwb|lab|lch|oklab|oklch|color)\\(`
/** A colour in css: a value, or a colour name standing in a declaration. */
const IN_CSS = new RegExp(`${VALUE}|(?<=:[^;{}]*)(?<![\\w-])(?:${NAMES})(?![\\w-])`, 'gi')
/** A colour in TypeScript: a value, a string that is a colour name, or a Tailwind utility of black or white (`contrast.test.ts` has its other colours). */
const IN_CODE = new RegExp(`${VALUE}|(['"])(?:${NAMES})\\1|(?<![\\w-])(?:bg|text|border|outline|ring|fill|stroke|shadow|divide|decoration|caret|from|via|to)-(?:white|black)(?![\\w-])`, 'gi')

const PALETTE = /:root\[data-theme='([\w-]+)'\]\s*\{\s*(--bg:[^}]*)\}/g
const theme = rules('src/styles/theme.css')
const palettes = [...theme.matchAll(PALETTE)].map(m => ({ name: m[1], tokens: [...m[2].matchAll(/(--[\w-]+)\s*:/g)].map(t => t[1]) }))

const TOKENS_WITH_A_COLOUR: [token: RegExp, why: string][] = [
  [/^--vendor-/, 'the marks of the harness vendors'],
  [/^--graph-kind-/, 'seven hues that tell the node kinds apart'],
  [/^--caption-close-hover-/, "Windows' close button: its red and the glyph on it"],
  [/^--(?:dialog|menu|card)-shadow$/, 'shadows, not a surface or a line'],
]

const FILES_WITH_A_COLOUR: [file: string, what: RegExp, why: string][] = [
  ['components/slot/chat/chat.css', /--code-[\w-]+: #[0-9a-f]{6};/g, 'the code colours (`chatCss.test.ts`)'],
  ['components/slot/richBranding.css', /--rich-brand: #[0-9a-f]{6};/g, 'the mark colour of a harness, as a tint'],
  ['harness-display/ClaudeMascot.tsx', /MASCOT_COLOR = '#[0-9a-f]{6}'/g, 'the mark of a harness'],
  ['harness-display/CodexMascot.tsx', /MASCOT_COLOR = '#[0-9a-f]{6}'/g, 'the mark of a harness'],
  ['components/slot/TerminalSlot.tsx', /(?:TERMINAL_(?:BACK|FORE)GROUND =|cursor:) '#[0-9a-f]{6}'/g, 'the terminal paints on a canvas and is dark in every theme (`TerminalSlot.test.tsx`)'],
  ['index.css', /var\(--bg, #[0-9a-f]{6}\)|var\(--scrollbar-thumb, rgba\([^)]*\)\)/g, 'the first paint, before a theme is set (`contrast.test.ts`)'],
  ['components/ui/scroll-area.css', /var\(--scrollbar-thumb, rgba\([^)]*\)\)/g, 'the same'],
]

describe('the palette', () => {
  it('is one block per theme, with the same names in each', () => {
    expect(palettes.map(p => p.name).sort()).toEqual([...THEME_NAMES].sort())
    for (const { name, tokens } of palettes) expect([...tokens].sort(), name).toEqual([...palettes[0].tokens].sort())
  })

  it('has every colour of theme.css but the named ones', () => {
    const rest = [...theme.replace(PALETTE, '').matchAll(/(--[\w-]+)(\s*:[^;}]*)/g)].filter(m => m[2].match(IN_CSS))
    expect(rest.filter(m => !TOKENS_WITH_A_COLOUR.some(([token]) => token.test(m[1]))).map(m => m[0])).toEqual([])
    for (const [token] of TOKENS_WITH_A_COLOUR) expect(rest.some(m => token.test(m[1])), `${token} excuses nothing`).toBe(true)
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
        return [...own.matchAll(path.endsWith('.css') ? IN_CSS : IN_CODE)].map(m => `${path}: ${m[0]}`)
      })
    expect(found).toEqual([])
    for (const [file, what] of FILES_WITH_A_COLOUR) expect(rules(`src/${file}`).match(what), `${file}: ${what} excuses nothing`).not.toBeNull()
  })
})
