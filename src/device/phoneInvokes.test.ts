// @vitest-environment node
// Every invoke the page names exists on a phone, or stands here with what the page does instead. A new one that only a PC has fails this test until its
//   caller is dealt with on a phone. Read from the sources: neither side can be asked at run time.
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

it('the page calls no invoke a phone does not have, but for the ones dealt with', () => {
  const phone = new Set([
    ...handlers(read('src-tauri/src/shell.rs'), 'tauri::generate_handler!['),
    ...handlers(read('src-tauri/src/mobile/run.rs'), 'shell::invoke_handler!['),
  ])
  const called = new Set(
    SOURCES.flatMap(path => {
      const text = read(path)
      const direct = [...text.matchAll(/\binvoke(?:<[^(]*>)?\(\s*'(\w+)'/g)]
      const named = [...text.matchAll(/\bCMD_\w+ = '(\w+)'/g)]
      return [...direct, ...named].map(m => m[1])
    }),
  )
  expect(called.size).toBeGreaterThan(50)
  const missing = [...called].filter(name => !phone.has(name)).sort()
  expect(missing).toEqual(Object.keys(PC_ONLY).sort())
})
