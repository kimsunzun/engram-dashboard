// @vitest-environment node
// Every invoke the page names exists on a phone, or stands here with what the page does instead. A new one that only a PC has fails this test until its
//   caller is dealt with on a phone. Read from the sources: neither side can be asked at run time. A name that cannot be read (built
//   at run time) fails it too.
// The invokes the PC and the phone each define are compared as well: a PC build does not compile the phone's, so nothing else tells that the two grew apart.
// ADR-0551

import ts from 'typescript'
import { expect, it } from 'vitest'

const ROOT = `${ts.sys.getCurrentDirectory().replace(/\\/g, '/')}/`
function read(path: string): string {
  const text = ts.sys.readFile(ROOT + path)
  if (text === undefined) throw new Error(`cannot read ${path}`)
  return text.replace(/\r\n/g, '\n')
}

/** What a phone's shell does not have. */
const PC_ONLY: Record<string, string> = {
  agent_row_shown: 'no light window is there to ask for a row',
  close_light_window: 'no light window is ever opened',
  launch_blocked_view: 'the window of refused starts is never opened',
  light_window_view: 'no light window is ever opened',
  discover_daemon: 'called only for a daemon on this machine',
  draft_quit_cancel: 'the quit question is not mounted',
  draft_quit_held: 'the quit question is not mounted',
  os_open_path: '"Open" is not shown',
  os_pick_folder: 'never called: a phone asks in the page (`FolderPickerDialog.tsx`)',
  os_reveal: 'no caller',
  read_daemon_info: 'called only for a daemon on this machine',
  reference_graph_window_viewer: 'no light window is ever opened',
  report_max_button_rect: 'no window buttons are drawn',
  settle_light_window_close: 'no light window is ever opened',
  show_agent_place: 'the page shows the preset slot itself (`agentLinks.ts`)',
}

/** What only a phone's shell has. */
const PHONE_ONLY = [
  'app_to_background',
  'phone_link_ask_again',
  'phone_link_new_id',
  'phone_link_remove_pc',
  'phone_link_set_methods',
  'phone_link_set_pc',
  'phone_link_state',
  'report_start',
]

/** Where an invoke of the phone differs from the PC's of the same name (`differences`). Tauri drops an argument that a command does not declare. */
const DIFFERS: Record<string, string[]> = {
  // It asks the PC instead of starting a daemon. The page uses no answer of either and takes both forms of a refusal (`daemonControl.ts`).
  daemon_start: ['PC only: timeout_ms: Option<u64>', 'PC only: console: Option<bool>', 'answer: DaemonInfoDto | ()', 'refusal: StartFailure | String'],
  // A phone's graph stands in a slot, for a person too.
  reference_graph_show: ['PC only: human: bool', 'PC only: viewer: Option<GraphPlaceWord>'],
  // The system sizes the window.
  report_window_min_width: ['PC only: width: u32', 'PC only: height: u32', 'PC only: seq: u32', 'PC only: epoch: u64'],
  // A phone shows them in a slot, not in a window beside the row.
  show_agent_presets: ['PC only: anchor: Option<BlockAnchor>'],
  // The page shows the reasons, not a window beside the row.
  show_launch_blocked: ['PC only: anchor: Option<BlockAnchor>'],
  // Refused: one slot does not fill the tab on a phone (ADR-0574); the slot menu does not offer it there.
  toggle_slot_expand: ['PC only: view_id: Uuid', 'PC only: slot_id: Uuid'],
  // No window is made ahead of its use.
  webview_painted: ['PC only: generation: Option<u32>'],
  window_role: ['PC only: adoptable: bool'],
  // Refused: a phone's page has one size (ADR-0578).
  zoom_window: ['PC only: step: ZoomStep'],
}

/** The entries of the handler list that starts at `marker`, without paths. */
function handlers(source: string, marker: string): string[] {
  const start = source.indexOf(marker)
  if (start < 0) throw new Error(`no ${marker}`)
  const list = source.slice(start + marker.length).replace(/#\[[^\]]*\]|\/\/.*$/gm, '')
  return [...list.slice(0, list.indexOf(']')).matchAll(/(\w+)\s*(?:,|$)/g)].map(m => m[1])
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

/** The sources of one side's folder of the shell, as one text. */
const side = (folder: string) =>
  ts.sys
    .readDirectory(`${ROOT}src-tauri/src/${folder}`, ['.rs'])
    .map(path => read(path.replace(/\\/g, '/').slice(ROOT.length)))
    .join('\n')

/** What the page sees of a command; `refusal` is absent where it never refuses. */
interface Command {
  args: string[]
  answer: string
  refusal?: string
}

/** Splits at the commas that stand in no bracket. */
function parts(list: string): string[] {
  const found = ['']
  let depth = 0
  for (const [piece] of list.matchAll(/->|[^]/g)) {
    if ('<([{'.includes(piece)) depth++
    if ('>)]}'.includes(piece)) depth--
    if (piece === ',' && depth === 0) found.push('')
    else found[found.length - 1] += piece
  }
  return found.map(part => part.trim()).filter(part => part !== '')
}

/** The commands a Rust source declares (as rustfmt writes them), without the parameters Tauri fills in. Throws at one it cannot read whole: a part left out would pass as no difference. */
function commands(source: string): Map<string, Command> {
  const found = new Map<string, Command>()
  const code = source.replace(/\/\/.*$/gm, '')
  const declared = /^#\[tauri::command\]\n(?:(?:#\[.*| *)\n)*(?:pub(?:\([^)]*\))? )?(?:async )?fn (\w+)\(([^]*?)\)(?: -> ([^{]+?))? \{/gm
  const plain = (type: string) => type.replace(/\s+/g, ' ').replace(/< /g, '<').replace(/,? >/g, '>').replace(/\b\w+::/g, '').trim()
  for (const [, name, params, returns] of code.matchAll(declared)) {
    // Two forms of one command, each under its own cfg.
    if (found.has(name)) throw new Error(`${name} is declared twice`)
    const args = parts(plain(params.replace(/#\[[^\]]*\]/g, ''))).map(arg => arg.replace(/^mut /, ''))
    for (const arg of args) if (!/^\w+: ./.test(arg)) throw new Error(`${name} has a parameter that is not "name: Type": ${arg}`)
    const answer = plain(returns ?? '()')
    const result = /^Result<(.*), (\w+)>$/.exec(answer)
    found.set(name, {
      args: args.filter(arg => !/: (?:State<.*|AppHandle|Window|WebviewWindow)$/.test(arg)),
      answer: result?.[1] ?? answer,
      refusal: result?.[2],
    })
  }
  const marked = code.split('#[tauri::command').length - 1
  if (marked !== found.size) throw new Error(`${marked} commands are marked, ${found.size} can be read`)
  return found
}

const typesOf = ({ args, answer, refusal }: Command): string[] => [...args, answer, refusal ?? ''].join(' ').match(/\b[A-Z]\w+/g) ?? []

/** For each command both sources declare, what the page would see differently. A type that both name and one of them declares counts too: two types of one name can grow apart. A phone may refuse less than the PC (the page is ready for a refusal), never more or in another form. */
function differences(pc: string, phone: string): Record<string, string[]> {
  const found: Record<string, string[]> = {}
  const onPhone = commands(phone)
  for (const [name, a] of commands(pc)) {
    const b = onPhone.get(name)
    if (b === undefined) continue
    const lines = [
      ...a.args.filter(arg => !b.args.includes(arg)).map(arg => `PC only: ${arg}`),
      ...b.args.filter(arg => !a.args.includes(arg)).map(arg => `phone only: ${arg}`),
    ]
    if (a.answer !== b.answer) lines.push(`answer: ${a.answer} | ${b.answer}`)
    if (b.refusal !== undefined && a.refusal !== b.refusal) lines.push(`refusal: ${a.refusal ?? 'none'} | ${b.refusal}`)
    const own = (type: string) => [pc, phone].some(source => new RegExp(`\\b(?:struct|enum|type) ${type}\\b`).test(source))
    lines.push(...new Set(typesOf(a).filter(type => typesOf(b).includes(type) && own(type)).map(type => `not one shared type: ${type}`)))
    if (lines.length > 0) found[name] = lines
  }
  return found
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
  const ways = ['switch_tab', 'phone_link_set_pc', 'daemon_connect', 'daemon_ensure', 'tab_drop', 'settings_get', 'keybindings_get', 'reference_graph_show']
  for (const name of ways) expect([...called]).toContain(name)
  // A command of a plugin: the phone's shell registers that plugin.
  const plugins = read('src-tauri/src/mobile/run.rs')
  const ofPlugin = (name: string) => plugins.includes(`tauri_plugin_${/^plugin:([\w-]+)\|/.exec(name)?.[1].replace(/-/g, '_')}::init()`)
  const missing = [...called].filter(name => !phone.has(name) && !ofPlugin(name)).sort()
  expect(missing).toEqual(Object.keys(PC_ONLY).sort())
})

it('a constant that two files give different values is read from its own file, and from another one not at all', () => {
  expect(CONSTANTS.get('CMD_GET')?.size).toBeGreaterThan(1)
  expect(invokes('own.ts', "const CMD_GET = 'its_own'\ninvoke(CMD_GET)").names).toEqual(['its_own'])
  expect(invokes('other.ts', 'invoke(CMD_GET)')).toEqual({ names: [], unread: ['other.ts: invoke(CMD_GET)'] })
})

it('an invoke that the PC and the phone both define is one to the page, but for the differences dealt with', () => {
  const [pc, phone] = [side('pc'), side('mobile')]
  const ofPc = handlers(read('src-tauri/src/pc/run.rs'), 'shell::invoke_handler![')
  const ofPhone = handlers(read('src-tauri/src/mobile/run.rs'), 'shell::invoke_handler![')
  // A name changed on one side only shows here.
  expect(ofPhone.filter(name => !ofPc.includes(name)).sort()).toEqual(PHONE_ONLY)
  // Each is read below.
  expect([...commands(pc).keys()]).toEqual(expect.arrayContaining(ofPc))
  expect([...commands(phone).keys()]).toEqual(expect.arrayContaining(ofPhone))
  expect(differences(pc, phone)).toEqual(DIFFERS)
})

it('every way in which two commands of one name differ is told', () => {
  const pc = [
    '#[tauri::command]',
    '#[allow(clippy::too_many_arguments)]',
    'pub async fn drop_it(',
    '    window: Window,',
    "    book: tauri::State<'_, Arc<Mutex<Book>>>,",
    '    at: Option<crate::wire::Place>,',
    '    w: u32,',
    ') -> Result<Reply, String> {',
  ].join('\n')
  expect([...commands(pc)]).toEqual([['drop_it', { args: ['at: Option<Place>', 'w: u32'], answer: 'Reply', refusal: 'String' }]])

  const phone = (params: string, returns: string, rest = '') => `#[tauri::command]\npub(crate) fn drop_it(${params})${returns} {\n}\n${rest}`
  const same = 'app: AppHandle, at: Option<Place>, w: u32'
  expect(differences(pc, phone(same, ' -> Result<Reply, String>'))).toEqual({})
  // Less refused on the phone is none, more is one.
  expect(differences(pc, phone(same, ' -> Reply'))).toEqual({})
  expect(differences(phone(same, ' -> Reply'), pc)).toEqual({ drop_it: ['refusal: none | String'] })
  for (const [other, line] of [
    [phone('w: u32', ' -> Reply'), ['PC only: at: Option<Place>']],
    [phone(`${same}, h: u32`, ' -> Reply'), ['phone only: h: u32']],
    [phone('at: Option<Place>, w: u64', ' -> Reply'), ['PC only: w: u32', 'phone only: w: u64']],
    [phone(same, ''), ['answer: Reply | ()']],
    [phone(same, ' -> Result<Reply, Refusal>'), ['refusal: String | Refusal']],
    [phone(same, ' -> Reply', 'struct Reply {'), ['not one shared type: Reply']],
  ] as const) {
    expect(differences(pc, other)).toEqual({ drop_it: line })
  }
})

it.each([
  ['a comment line', '// Where it was let go, if it was.\n    at: Place'],
  ['a comment with a signature in it', '// once (at: Place) -> Reply {\n    at: Place'],
  ['an attribute', '#[allow(unused_variables)]\n    at: Place'],
  ['mut', 'mut at: Place'],
])('%s in front of an argument does not hide it', (_, argument) => {
  const source = `#[tauri::command]\npub fn drop_it(\n    book: State<'_, Arc<Book>>,\n    ${argument},\n    w: u32,\n) -> Reply {`
  expect(commands(source).get('drop_it')?.args).toEqual(['at: Place', 'w: u32'])
})

it('a command that cannot be read whole is an error', () => {
  const command = (params: string) => `#[tauri::command]\nfn drop_it(${params}) {\n}\n`
  expect(() => commands(command("book: State<'_, Book>, Place { x, y }: Place"))).toThrow('drop_it has a parameter that is not "name: Type": Place { x, y }: Place')
  expect(() => commands(`#[cfg(windows)]\n${command('w: u32')}#[cfg(unix)]\n${command('w: u64')}`)).toThrow('drop_it is declared twice')
  expect(() => commands(command('w: u32').replace('command]', 'command(async)]'))).toThrow('1 commands are marked, 0 can be read')
})
