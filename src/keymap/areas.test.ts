// Chain derivation from DOM fixtures (ADR-0526) and the target arguments read from it.

import { afterEach, describe, expect, it } from 'vitest'

import { areaChain, chainTargetArgs, isTypingTarget, matchArea } from './areas'

function html(markup: string): void {
  document.body.innerHTML = markup
}
const q = (sel: string): Element => {
  const el = document.querySelector(sel)
  if (!el) throw new Error(`no ${sel}`)
  return el
}
const areas = (target: Element | null) => areaChain(target).map(l => l.area)

afterEach(() => {
  document.body.innerHTML = ''
})

const FRAME = (id: string, content: boolean, inner: string) =>
  `<div class="engram-slot-frame" data-slot-id="${id}"${content ? ' data-content-slot="1"' : ''}>${inner}</div>`

const LAYOUT = `
  <div data-window-label="main"><div data-view-id="V1" id="tab-head">t</div><input id="tab-rename" /></div>
  <div data-testid="tab-canvas" data-view-id="V1">
    ${FRAME('S-chat', true, '<div id="chat" data-rich-live="1" data-agent-id="A1" tabindex="-1"><p id="chat-body">x</p><textarea id="chat-input"></textarea></div>')}
    ${FRAME('S-term', true, '<div data-agent-id="A2"><div class="xterm"><textarea id="xterm-helper"></textarea></div></div>')}
    ${FRAME('S-tree', false, '<div data-agent-list="1"><div id="tree-row" tabindex="0">row</div><input id="tree-rename" /></div>')}
    ${FRAME('S-settings', false, '<input id="settings-input" />')}
    ${FRAME('S-usage', true, '<div id="summary"><button id="refresh">r</button></div><div data-engram-overlay="1" id="usage-popup"><input type="checkbox" id="toggle" /></div>')}
  </div>`

describe('areaChain — DOM fixtures', () => {
  it('chat body: chat → slot → global', () => {
    html(LAYOUT)
    expect(areas(q('#chat-body'))).toEqual(['chat', 'slot', 'global'])
    expect(areas(q('#chat'))).toEqual(['chat', 'slot', 'global'])
  })

  it('chat input: chat > textInput → textInput → chat → slot → global', () => {
    html(LAYOUT)
    expect(areas(q('#chat-input'))).toEqual(['chat > textInput', 'textInput', 'chat', 'slot', 'global'])
  })

  it('xterm helper textarea: terminal, never textInput', () => {
    html(LAYOUT)
    expect(areas(q('#xterm-helper'))).toEqual(['terminal', 'slot', 'global'])
  })

  it('rename inputs inside the tab bar and the tree get their composite area', () => {
    html(LAYOUT)
    expect(areas(q('#tab-rename'))).toEqual(['tabbar > textInput', 'textInput', 'tabbar', 'global'])
    expect(areas(q('#tree-rename'))).toEqual(['agentlist > textInput', 'textInput', 'agentlist', 'slot', 'global'])
  })

  it('settings input (no owner but the slot): textInput → slot → global', () => {
    html(LAYOUT)
    expect(areas(q('#settings-input'))).toEqual(['textInput', 'slot', 'global'])
  })

  it('usage popup: a checkbox inside is textInput → popup → slot; its summary row button is slot; the body is global', () => {
    html(LAYOUT)
    expect(areas(q('#toggle'))).toEqual(['textInput', 'popup', 'slot', 'global'])
    expect(areas(q('#usage-popup'))).toEqual(['popup', 'slot', 'global'])
    expect(areas(q('#refresh'))).toEqual(['slot', 'global'])
    expect(areas(document.body)).toEqual(['global'])
    expect(areas(null)).toEqual(['global'])
  })

  it('a library slot and the preset editor in it: presetEditor → libraryScreen → slot; the editor card in the top layer: presetEditor alone', () => {
    html(
      `${FRAME('S-lib', false, '<div data-library-slot="2"><button id="lib">l</button><input id="search" /><div data-focus-scope="preset-editor"><button id="row">r</button></div></div>')}
       <div data-focus-scope="preset-editor"><button id="card">c</button></div>
       <div data-focus-scope="other"><button id="other">o</button></div>`,
    )
    expect(areas(q('#lib'))).toEqual(['libraryScreen', 'slot', 'global'])
    expect(areas(q('#search'))).toEqual(['textInput', 'libraryScreen', 'slot', 'global'])
    expect(areas(q('#row'))).toEqual(['presetEditor', 'libraryScreen', 'slot', 'global'])
    expect(areas(q('#card'))).toEqual(['presetEditor', 'global'])
    expect(areas(q('#other'))).toEqual(['global'])
  })

  it('isTypingTarget: a text input and anything inside a terminal; not a button, not nothing', () => {
    html(LAYOUT)
    expect(['#chat-input', '#toggle', '#xterm-helper'].map(s => isTypingTarget(q(s)))).toEqual([true, true, true])
    expect([q('#refresh'), null].map(isTypingTarget)).toEqual([false, false])
  })

  it('contenteditable counts by isContentEditable (an editable element yes, a "false" island no)', () => {
    html('<div id="ed"></div><div id="island"></div>')
    Object.defineProperty(q('#ed'), 'isContentEditable', { get: () => true })
    Object.defineProperty(q('#island'), 'isContentEditable', { get: () => false })
    expect(areas(q('#ed'))).toEqual(['textInput', 'global'])
    expect(areas(q('#island'))).toEqual(['global'])
  })
})

// The effective-editability contract of the old focus guard (ADR-0055 `isEditableTarget`) now decides the `textInput` area.
// ★jsdom does not implement HTMLElement.isContentEditable★ — these tests plant a spec-compliant getter (effective editability by walking
//   up the contenteditable chain; plaintext-only, inheritance and "false" island boundaries per spec). Production code is untouched.
function withSpecContentEditable(el: HTMLElement): HTMLElement {
  Object.defineProperty(el, 'isContentEditable', {
    configurable: true,
    get(this: HTMLElement): boolean {
      for (let node: HTMLElement | null = this; node; node = node.parentElement) {
        const v = node.getAttribute?.('contenteditable')
        if (v != null) {
          const lc = v.toLowerCase()
          return lc === '' || lc === 'true' || lc === 'plaintext-only'
        }
      }
      return false
    },
  })
  return el
}

describe('textInput detection (the old ADR-0055 focus guard contract)', () => {
  const isText = (el: Element | null) => areaChain(el)[0].area === 'textInput'
  const mk = (tag: string, ce?: string): HTMLElement => {
    const el = document.body.appendChild(document.createElement(tag))
    if (ce !== undefined) el.setAttribute('contenteditable', ce)
    return withSpecContentEditable(el)
  }

  it('<input>, <textarea> and <select> are text inputs', () => {
    expect(isText(mk('input'))).toBe(true)
    expect(isText(mk('textarea'))).toBe(true)
    expect(isText(mk('select'))).toBe(true)
  })

  it('contenteditable "true" and "plaintext-only", and elements inside them, are text inputs', () => {
    const t1 = mk('div', 'true')
    expect(isText(withSpecContentEditable(t1.appendChild(document.createElement('span'))))).toBe(true)
    const t2 = mk('div', 'plaintext-only')
    expect(isText(t2)).toBe(true)
    expect(isText(withSpecContentEditable(t2.appendChild(document.createElement('span'))))).toBe(true)
  })

  it('contenteditable="false" and a "false" island inside an editable ancestor are not (FIX-A)', () => {
    expect(isText(mk('div', 'false'))).toBe(false)
    const editable = mk('div', 'true')
    const island = withSpecContentEditable(editable.appendChild(document.createElement('button')))
    island.setAttribute('contenteditable', 'false')
    expect(isText(withSpecContentEditable(island.appendChild(document.createElement('span'))))).toBe(false)
  })

  it('a plain <div> is not; a null target is only global', () => {
    expect(isText(mk('div'))).toBe(false)
    expect(areaChain(null).map(l => l.area)).toEqual(['global'])
  })
})

describe('chainTargetArgs', () => {
  it('slot frame gives slotId and the tab canvas viewId; chat gives agentId', () => {
    html(LAYOUT)
    expect(chainTargetArgs(areaChain(q('#chat-input')), false)).toEqual({ slotId: 'S-chat', viewId: 'V1', agentId: 'A1' })
  })

  it('terminal gives agentId from the TerminalSlot root above .xterm', () => {
    html(LAYOUT)
    expect(chainTargetArgs(areaChain(q('#xterm-helper')), false)).toEqual({ slotId: 'S-term', viewId: 'V1', agentId: 'A2' })
  })

  it('tab bar gives window and no slot (the tab head is not under a slot frame)', () => {
    html(LAYOUT)
    expect(chainTargetArgs(areaChain(q('#tab-rename')), false)).toEqual({ window: 'main' })
  })

  it('agent tree: other slot commands target the tree frame, placesContent commands get no slot target', () => {
    html(LAYOUT)
    expect(chainTargetArgs(areaChain(q('#tree-row')), false)).toEqual({ slotId: 'S-tree', viewId: 'V1' })
    expect(chainTargetArgs(areaChain(q('#tree-row')), true)).toEqual({})
    expect(chainTargetArgs(areaChain(q('#chat-body')), true)).toEqual({ slotId: 'S-chat', viewId: 'V1', agentId: 'A1' })
  })
})

describe('matchArea', () => {
  it('exact, then ignoring case; nothing else is folded', () => {
    expect(matchArea('chat > textInput')).toBe('chat > textInput')
    expect(matchArea('CHAT > TEXTINPUT')).toBe('chat > textInput')
    expect(matchArea('Global')).toBe('global')
    expect(matchArea('chat>textInput')).toBeUndefined()
    expect(matchArea(' global')).toBeUndefined()
    expect(matchArea('popup > textInput')).toBeUndefined()
    expect(matchArea(3)).toBeUndefined()
  })
})
