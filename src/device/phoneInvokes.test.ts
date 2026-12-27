// @vitest-environment node
// Every invoke the page names exists on a phone, or stands here with what the page does instead. A new one that only a PC has fails this test until its
//   caller is dealt with on a phone. Read from the sources: neither side can be asked at run time. A name that cannot be read (built
//   at run time) fails it too.
// ADR-0551

import ts from 'typescript'
import { expect, it } from 'vitest'

const ROOT = `${ts.sys.getCurrentDirectory().replace(/\\/g, '/')}/`
function read(path: string): string {
  const text = ts.sys.readFile(ROOT + path)
  if (text === undefined) throw new Error(`cannot read ${path}`)
  return text
}

/** What a phone's shell does not have. */
const PC_ONLY: Record<string, string> = {
  close_launch_blocked: 'the window of refused starts is never opened',
  launch_blocked_view: 'the window of refused starts is never opened',
  discover_daemon: 'called only for a daemon on this machine',
  draft_quit_cancel: 'the quit question is not mounted',
  draft_quit_held: 'the quit question is not mounted',
  os_open_path: '"Open" is not shown',
  os_pick_folder: 'refused, and shown as a failure, until the phone has a picker of its own',
  os_reveal: 'no caller',
  read_daemon_info: 'called only for a daemon on this machine',
  report_max_button_rect: 'no window buttons are drawn',
  show_launch_blocked: 'refused, and logged: the row shows the reasons',
}

/** The entries of the handler list that starts at `marker`, without paths. */
function handlers(source: string, marker: string): string[] {
  const start = source.indexOf(marker)
  if (start < 0) throw new Error(`no ${marker}`)
  const list = source.slice(start + marker.length, source.indexOf(']', start)).replace(/#\[[^\]]*\]|\/\/.*$/gm, '')
  return [...list.matchAll(/(\w+)\s*(?:,|$)/g)].map(m => m[1])
}

/** The page's own sources, without tests and their helpers. */
const SOURCES = ts.sys
  .readDirectory(`${ROOT}src`, ['.ts', '.tsx'], undefined, ['**/*'])
  .map(path => path.replace(/\\/g, '/').slice(ROOT.length))
  .filter(path => !/\.test\.|\/testing\/|\/__tests__\//.test(path))

/** The string constants a source declares: name and value. */
const constantsOf = (text: string) => [...text.matchAll(/\bconst (\w+)(?::[^=\n]+)? = '(\w+)'/g)].map(m => [m[1], m[2]] as const)

/** Those of the whole page: a name can stand in one of another file, and two files can give one name different values. */
const CONSTANTS = new Map<string, Set<string>>()
for (const [name, value] of SOURCES.flatMap(path => constantsOf(read(path)))) CONSTANTS.set(name, (CONSTANTS.get(name) ?? new Set()).add(value))

const walk = (node: ts.Node, visit: (node: ts.Node) => void) => {
  visit(node)
  node.forEachChild(child => walk(child, visit))
}

/** The function around `node` that has a parameter `name`. */
function takes(node: ts.Node, name: string): ts.SignatureDeclaration | undefined {
  for (let up = node.parent; up !== undefined; up = up.parent) {
    if (ts.isFunctionLike(up) && up.parameters.some(p => ts.isIdentifier(p.name) && p.name.text === name)) return up
  }
}

/** The invokes one source names, through its own functions that hand a name on too; `unread` = calls whose name is not to be seen, one that has two values in other files included. */
function invokes(path: string, text = read(path)): { names: string[]; unread: string[] } {
  const source = ts.createSourceFile(path, text, ts.ScriptTarget.Latest, true)
  const own = new Map(constantsOf(text))
  const valueOf = (name: string): string | undefined => {
    const elsewhere = [...(CONSTANTS.get(name) ?? [])]
    return own.get(name) ?? (elsewhere.length === 1 ? elsewhere[0] : undefined)
  }
  const names: string[] = []
  const unread: string[] = []
  const callers = new Set(['invoke'])
  // A set takes in what is added while it is walked.
  for (const caller of callers) {
    walk(source, node => {
      if (!ts.isCallExpression(node) || node.arguments.length === 0) return
      const callee = ts.isPropertyAccessExpression(node.expression) ? node.expression.name : node.expression
      if (!ts.isIdentifier(callee) || callee.text !== caller) return
      const read = (arg: ts.Expression): void => {
        if (ts.isStringLiteral(arg)) names.push(arg.text)
        else if (ts.isConditionalExpression(arg)) [arg.whenTrue, arg.whenFalse].forEach(read)
        else if (ts.isIdentifier(arg) && valueOf(arg.text) !== undefined) names.push(valueOf(arg.text)!)
        else {
          const on = ts.isIdentifier(arg) ? takes(node, arg.text) : undefined
          const handsOn = on?.name ?? (on?.parent && (ts.isVariableDeclaration(on.parent) || ts.isPropertyAssignment(on.parent)) ? on.parent.name : undefined)
          if (handsOn !== undefined && ts.isIdentifier(handsOn)) callers.add(handsOn.text)
          else unread.push(`${path}: ${node.getText().slice(0, 80)}`)
        }
      }
      read(node.arguments[0])
    })
  }
  return { names, unread }
}

it('the page calls no invoke a phone does not have, but for the ones dealt with', () => {
  const phone = new Set([
    ...handlers(read('src-tauri/src/shell.rs'), 'tauri::generate_handler!['),
    ...handlers(read('src-tauri/src/mobile/run.rs'), 'shell::invoke_handler!['),
  ])
  const found = SOURCES.filter(path => /\binvoke\b/.test(read(path))).map(path => invokes(path))
  expect(found.flatMap(f => f.unread)).toEqual([])
  const called = new Set(found.flatMap(f => f.names))
  // One of each way a name is written: outright, one of two, a constant, a constant whose name another file has too, through a function of the file.
  const ways = ['switch_tab', 'phone_link_set_pc', 'daemon_connect', 'daemon_ensure', 'tab_drop', 'settings_get', 'keybindings_get', 'reference_graph_open']
  for (const name of ways) expect([...called]).toContain(name)
  const missing = [...called].filter(name => !phone.has(name)).sort()
  expect(missing).toEqual(Object.keys(PC_ONLY).sort())
})

it('a constant that two files give different values is read from its own file, and from another one not at all', () => {
  expect(CONSTANTS.get('CMD_GET')?.size).toBeGreaterThan(1)
  expect(invokes('own.ts', "const CMD_GET = 'its_own'\ninvoke(CMD_GET)").names).toEqual(['its_own'])
  expect(invokes('other.ts', 'invoke(CMD_GET)')).toEqual({ names: [], unread: ['other.ts: invoke(CMD_GET)'] })
})
