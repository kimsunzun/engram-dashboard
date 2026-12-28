// A screen takes its buttons and fields from the shared parts in this folder and draws none of its own (ADR-0546 decision 2, ui-rules R25 · R30):
// every raw control elsewhere in the shipped sources is in the list below, with why it is not a shared part. `SoftDisabledButton` is one too: it is
// the bare button under the shared parts, and a screen that uses it draws the look itself.
// The sources are parsed, so a tag named in a comment or a string does not count. Seen: a tag, or a role in a `role=` attribute, written out in JSX,
// and a tag written out in `createElement(…)`. Not seen: a tag or a role that comes from a variable or is computed, a role in a spread object or in the
// props of `createElement(…)`, and `SoftDisabledButton` reached other than by an import or re-export of its own module.

import ts from 'typescript'
import { describe, expect, it } from 'vitest'

const TAGS = new Set(['button', 'input', 'textarea', 'select'])
// A plain box that says it is one of these is the same thing by another way.
const ROLES = new Set(['button', 'checkbox', 'radio', 'switch', 'textbox', 'searchbox', 'combobox', 'spinbutton', 'slider'])
const BARE = 'SoftDisabledButton'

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
  'components/preset/AddItemsPopover.tsx': {
    controls: [BARE],
    why: 'the pinned "Built in" row over the search: it has the height and the look of the result rows under it',
  },
  'components/preset/NewAgentPresetPicker.tsx': {
    controls: [BARE],
    why: 'the pinned rows over the search (None, Default): rows of a list, with the look of a selected row',
  },
  'components/preset/ProblemList.tsx': {
    controls: [BARE],
    why: 'a problem line that goes to its row: a line of a list in the colour of its severity, beside lines that go nowhere',
  },
  'components/slot/RichSlot.tsx': {
    controls: ['textarea'],
    why: 'the chat composer: one element that keeps its focus through two layouts (ADR-0145), with the look of the VS Code chat input',
  },
  'components/slot/UsageSlot.tsx': {
    controls: ['button'],
    why: 'the whole usage display is the press area; it has no look of a button',
  },
  'device/MoveUnderPicker.tsx': {
    controls: [BARE],
    why: 'a place an agent can move to: a row of a list, in the form of the agent monitoring picker',
  },
  'device/FolderPickerDialog.tsx': {
    controls: [BARE, BARE],
    why: 'the folders to open and the way up: rows of a list, as in the agent monitoring picker',
  },
  'slots/library/list/ListTable.tsx': {
    controls: [BARE],
    why: 'a column head that sorts: it fills its cell of the table and takes the head row\'s colour',
  },
  'slots/library/tree/UnsavedDrafts.tsx': {
    controls: [BARE],
    why: 'a preset in the list of unsaved drafts: a row of a list, cut to the popup',
  },
}

const SRC = `${ts.sys.getCurrentDirectory().replace(/\\/g, '/')}/src/`

/** The control roles written in a `role` value, also as one of its choices. */
function rolesIn(value: ts.Node): string[] {
  if (ts.isStringLiteralLike(value)) return ROLES.has(value.text) ? [`role=${value.text}`] : []
  const found: string[] = []
  ts.forEachChild(value, child => void found.push(...rolesIn(child)))
  return found
}

/** Every way `rawControls` sees one has one of these words, so a source without them is not parsed. */
const HINT = new RegExp(`<(?:${[...TAGS].join('|')})\\b|\\brole\\b|createElement|${BARE}`)

/** The raw controls of one source, in the order they are written. */
function rawControls(text: string): string[] {
  const found: string[] = []
  if (!HINT.test(text)) return found
  /** What `BARE` is called here, and the names its whole module goes by. */
  const bare = new Set<string>()
  const modules = new Set<string>()
  const visitImport = ({ moduleSpecifier, importClause }: ts.ImportDeclaration): void => {
    if (!ts.isStringLiteralLike(moduleSpecifier) || !moduleSpecifier.text.endsWith(`/${BARE}`)) return
    const names = importClause?.namedBindings
    if (names && ts.isNamespaceImport(names)) modules.add(names.name.text)
    else for (const name of names?.elements ?? []) if ((name.propertyName ?? name.name).text === BARE) bare.add(name.name.text)
  }
  const visit = (node: ts.Node): void => {
    if (ts.isImportDeclaration(node)) return visitImport(node)
    if (ts.isJsxClosingElement(node)) return
    // Any use of it, not only a tag: under another name or handed on, it is the same button.
    if (ts.isIdentifier(node) && bare.has(node.text)) found.push(BARE)
    if (ts.isPropertyAccessExpression(node)) {
      if (node.name.text === BARE && modules.has(node.expression.getText())) found.push(BARE)
      return visit(node.expression)
    }
    if (ts.isExportDeclaration(node) && node.moduleSpecifier) {
      if (ts.isStringLiteralLike(node.moduleSpecifier) && node.moduleSpecifier.text.endsWith(`/${BARE}`)) found.push(BARE)
      return
    }
    if (ts.isJsxOpeningElement(node) || ts.isJsxSelfClosingElement(node)) {
      const tag = node.tagName.getText()
      if (TAGS.has(tag)) found.push(tag)
      for (const attribute of node.attributes.properties) {
        if (!ts.isJsxAttribute(attribute) || attribute.name.getText() !== 'role') continue
        // A shared part given a role (a menu row, a tab) is a shared part.
        if (/^[a-z]/.test(tag) && attribute.initializer) found.push(...rolesIn(attribute.initializer))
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
  it('sees a control written as a tag, a role attribute or a createElement tag, and nothing in a comment, a string or a shared part', () => {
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
          <div role={on ? 'slider' : undefined} />
        </div>
      )
      const made = React.createElement('select', null)
    `
    expect(rawControls(source)).toEqual(['role=button', 'button', 'input', 'role=checkbox', 'role=slider', 'select'])
  })

  it('sees the bare button of the shared parts under every name an import or a re-export of its module gives it, and not its type', () => {
    const source = `
      import { SoftDisabledButton, type SoftDisabledButtonProps } from '../ui/SoftDisabledButton'
      import { SoftDisabledButton as Row } from '../../components/ui/SoftDisabledButton'
      import * as raw from '@/components/ui/SoftDisabledButton'
      export { SoftDisabledButton as Line } from '../ui/SoftDisabledButton'
      type Props = SoftDisabledButtonProps
      const drawn = <SoftDisabledButton><Row>a</Row><raw.SoftDisabledButton /></SoftDisabledButton>
      const made = createElement(SoftDisabledButton)
    `
    expect(rawControls(source)).toEqual(Array(5).fill('SoftDisabledButton'))
    // A part of the same name from elsewhere is not it.
    expect(rawControls("import { Row } from './rows'\nconst drawn = <Row />")).toEqual([])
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
