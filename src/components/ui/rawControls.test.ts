// A screen takes its buttons and fields from the shared parts in this folder and draws none of its own (ADR-0546 decision 2, ui-rules R25 · R30):
// every raw control element elsewhere in the shipped sources is in the list below, with why it is not a shared part.
// The sources are parsed, so a tag named in a comment or a string does not count. Not seen: an element made from a computed tag name.

import ts from 'typescript'
import { describe, expect, it } from 'vitest'

const TAGS = new Set(['button', 'input', 'textarea', 'select'])
// A plain box that says it is one of these is the same thing by another way.
const ROLES = new Set(['button', 'checkbox', 'switch', 'textbox', 'searchbox'])

interface Allowed {
  controls: string[]
  why: string
}
const ALLOWED: Record<string, Allowed> = {
  'components/agent/AgentList.tsx': {
    controls: ['input'],
    why: 'the rename box inside a tree row: it takes the text and the height of the row it stands in',
  },
  'components/layout/TabBar.tsx': {
    controls: ['input', 'button', 'button'],
    why: "the tab strip follows Chrome's own measures (ADR-0298): the name box fits a tab head, the close button and + are round",
  },
  'components/layout/titleRow/CaptionButtons.tsx': {
    controls: ['button'],
    why: "the window's minimize, maximize and close buttons follow the caption buttons of Windows",
  },
  'components/slot/RichSlot.tsx': {
    controls: ['textarea'],
    why: 'the chat composer: one element that keeps its focus through two layouts (ADR-0145), with the look of the VS Code chat input',
  },
  'components/slot/UsageSlot.tsx': {
    controls: ['button'],
    why: 'the whole usage display is the press area; it has no look of a button',
  },
}

const SRC = `${ts.sys.getCurrentDirectory().replace(/\\/g, '/')}/src/`

/** The raw controls of one source, in the order they are written. */
function rawControls(text: string): string[] {
  const found: string[] = []
  const visit = (node: ts.Node): void => {
    if (ts.isJsxOpeningElement(node) || ts.isJsxSelfClosingElement(node)) {
      const tag = node.tagName.getText()
      if (TAGS.has(tag)) found.push(tag)
      for (const attribute of node.attributes.properties) {
        if (!ts.isJsxAttribute(attribute) || attribute.name.getText() !== 'role') continue
        const value = attribute.initializer && ts.isJsxExpression(attribute.initializer) ? attribute.initializer.expression : attribute.initializer
        // A shared part given a role (a menu row, a tab) is a shared part.
        if (/^[a-z]/.test(tag) && value && ts.isStringLiteralLike(value) && ROLES.has(value.text)) found.push(`role=${value.text}`)
      }
    } else if (ts.isCallExpression(node) && /(^|\.)createElement$/.test(node.expression.getText())) {
      const [tag] = node.arguments
      if (tag && ts.isStringLiteralLike(tag) && TAGS.has(tag.text)) found.push(tag.text)
    }
    ts.forEachChild(node, visit)
  }
  visit(ts.createSourceFile('source.tsx', text, ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX))
  return found
}

describe('raw controls outside the shared parts', () => {
  it('sees a control however it is written, and nothing in a comment, a string or a shared part', () => {
    const source = `
      // <button> in a comment
      const text = '<input>'
      const drawn = (
        <div role="button">
          <Button role="tab" />
          <button
            type="button"
          />
          {many.map(() => <input key={1} />)}
          <span role={'checkbox'} />
        </div>
      )
      const made = React.createElement('select', null)
    `
    expect(rawControls(source)).toEqual(['role=button', 'button', 'input', 'role=checkbox', 'select'])
  })

  it('every one is in the list, and nothing is listed that is gone', () => {
    const files = ts.sys
      .readDirectory(SRC, ['.tsx', '.ts'])
      .map(path => path.replace(/\\/g, '/').slice(SRC.length))
      .filter(path => !path.startsWith('components/ui/') && !/\.test\.tsx?$/.test(path) && !path.includes('/testing/'))
    // The walk finds the sources: a wrong folder would pass with nothing read.
    expect(files).toContain('App.tsx')
    const found = files.map(path => [path, rawControls(ts.sys.readFile(SRC + path) ?? '')] as const).filter(([, controls]) => controls.length > 0)
    expect(Object.fromEntries(found)).toEqual(Object.fromEntries(Object.entries(ALLOWED).map(([path, { controls }]) => [path, controls])))
  })
})
