// ADR-0372 · ADR-0491: every launch notice and block code renders from code + args through `t()`, in both languages — the
//   daemon's English `text` only for a notice code this build does not know or a known one whose args do not read.

import { afterEach, describe, expect, it } from 'vitest'

import type { LaunchNoticeRow, ProblemRow } from '../api/busTypes'
import { setLanguage, t } from '../i18n'
import {
  blockReasonText,
  blockReasonTooltip,
  FOLDER_LISTING_CAP,
  launchNoticeText,
  TAG_KEY_FIX_REMOVE,
  TAG_KEY_FIX_RENAME,
} from './launchText'
import launchTextSource from './launchText.ts?raw'
import agentLaunchSource from '../../crates/engram-dashboard-agent/src/launch.rs?raw'
import hookAssemblySource from '../../plugins/builtin-agent-harnesses/src/codex/hook_assembly.rs?raw'
import libraryCommandsSource from '../../crates/engram-dashboard-agent/src/library_commands/preset_verbs.rs?raw'
import backendHooksSource from '../../crates/engram-dashboard-agent/src/backend/hooks.rs?raw'
import resolveSource from '../../crates/engram-dashboard-asset-library/src/resolve.rs?raw'
import formatReadSource from '../../crates/engram-dashboard-asset-library/src/format/read.rs?raw'
import formatModSource from '../../crates/engram-dashboard-asset-library/src/format/mod.rs?raw'
import formatHooksSource from '../../crates/engram-dashboard-asset-library/src/format/hooks.rs?raw'
import gateSource from '../../crates/engram-dashboard-asset-library/src/gate.rs?raw'
import libraryLibSource from '../../crates/engram-dashboard-asset-library/src/lib.rs?raw'
import libraryLaunchSource from '../../crates/engram-dashboard-asset-library/src/launch.rs?raw'

afterEach(() => {
  setLanguage('en')
})

const DAEMON_TEXT = 'Notice: the daemon wording'

function notice(code: string, args: unknown, line: number | null = null): LaunchNoticeRow {
  return { code, args, line, text: DAEMON_TEXT }
}

function broken(code: string, args: unknown = {}, item = 'team/x.yaml'): ProblemRow {
  return { kind: 'broken', item, via: [], items: null, code, args, line: null }
}

/** One row per notice code the daemon emits (agent `launch.rs` · the codex harness plugin · `acp`), with args of the documented shape. */
const NOTICES: LaunchNoticeRow[] = [
  notice('codex-terminal-omitted', { instructions: ['team/i.md'], skills: ['review'] }),
  notice('codex-terminal-folder-omitted', { folder: 'D:/rules', items: ['AGENTS.md'] }),
  notice('codex-same-name-skills', { name: 'review', paths: ['D:/a', 'D:/b'] }),
  notice('folder-listing-partial', { folder: 'D:/big' }),
  notice('folder-listing-skipped', { folder: 'D:/f', paths: ['locked'] }),
  notice('builtin-unavailable', { path: 'built-in/presets/default.yaml', why: 'gone' }),
  notice('missing-item-skipped', { item: 'team/a.md', via: ['team/p.yaml'] }, 4),
  notice('library-unavailable-skipped', { mount: 'team', message: 'missing', items: ['team/a.md'] }),
  notice('codex-hooks-left-off', { hook: 'team/hooks/h', event: 'Stop', why: 'event' }),
  notice('codex-raw-hooks-trusted', { settings: [{ source: 'team/s.yaml', digest: 'd' }] }),
  notice('codex-hooks-untrusted', { why: 'untrusted', hooks: ['team/hooks/h'] }),
  notice('acp-no-system-prompt', {}),
  notice('acp-instructions-deferred', {}),
  notice('acp-resumed-without-history', {}),
]

/**
 * Every block code a launch check can name (asset-library problems, the harnesses' settings · skill · command-line checks, hooks,
 * a harness that cannot answer). The codes declared as Rust constants are pinned to their source below; the codex settings · skill ·
 * command-line codes are string literals in the codex harness plugin and are listed here by hand.
 */
const BLOCK_CODES = [
  'not-found',
  'folder-not-found',
  'folder-unreadable',
  'yaml-syntax',
  'kind-unknown',
  'wrong-kind',
  'field-invalid',
  'item-shape-invalid',
  'item-path-invalid',
  'preset-multi-document',
  'preset-cycle',
  'harness-tag-unknown',
  'harness-tag-not-allowed',
  'tag-key-renamed',
  'agent-harness-unavailable',
  'folder-path-relative',
  'folder-path-cli-unsafe',
  'skill-name-invalid',
  'skill-name-conflict',
  'library-unavailable',
  'path-through-link',
  'library-read-failed',
  'hook-shape-invalid',
  'hook-path-unsafe',
  'hooks-not-loaded',
  'codex-passthrough-hooks',
  'codex-hooks-unreadable',
  'codex-hook-line-refused',
  'codex-config-not-a-list',
  'codex-config-line-invalid',
  'codex-config-unsafe-char',
  'codex-priming-unsafe-char',
  'command-line-too-long',
  'codex-skill-file-name',
  'codex-skill-no-front-matter',
  'codex-skill-front-matter',
  'codex-skill-name-too-long',
  'codex-skill-description-empty',
  'codex-working-folder-unsafe',
  'working-folder-not-found',
]

describe('launch notices', () => {
  it('every notice code has its own wording, translated', () => {
    for (const row of NOTICES) {
      const en = launchNoticeText(row)
      expect(en, row.code).not.toBe(DAEMON_TEXT)
      expect(en, row.code).not.toMatch(/undefined|\{\w+\}/)
      setLanguage('ko')
      expect(launchNoticeText(row), row.code).not.toBe(en)
      setLanguage('en')
    }
  })

  it('says where a skipped item is listed, with its line', () => {
    expect(launchNoticeText(NOTICES[6])).toBe(
      t('launch.missingItemSkipped', { item: 'team/a.md', place: t('launch.placeListedLine', { preset: 'team/p.yaml', line: '4' }) }),
    )
    const attached = notice('missing-item-skipped', { item: 'folder:D:/gone', via: [] })
    expect(launchNoticeText(attached)).toBe(
      t('launch.missingFolderSkipped', { folder: 'D:\\gone', place: t('launch.placeAttached') }),
    )
  })

  it('names at most three skipped entries, then how many more', () => {
    const row = notice('folder-listing-skipped', { folder: 'D:/f', paths: ['a', 'b', 'c', 'd', 'e'] })
    expect(launchNoticeText(row)).toBe(
      t('launch.folderListingSkipped', { folder: 'D:\\f', paths: t('launch.andMore', { list: 'a, b, c', count: '2' }) }),
    )
  })

  it("translates the daemon's mount-state word", () => {
    setLanguage('ko')
    expect(launchNoticeText(NOTICES[7])).toContain(t('launch.mountMissing'))
  })

  it("an unknown code or args that do not read show the daemon's own line", () => {
    expect(launchNoticeText(notice('a-newer-notice', { x: 1 }))).toBe(DAEMON_TEXT)
    expect(launchNoticeText(notice('builtin-unavailable', { path: 5 }))).toBe(DAEMON_TEXT)
    expect(launchNoticeText(notice('missing-item-skipped', { item: 'team/a.md' }))).toBe(DAEMON_TEXT)
  })

  it('shows an OS path with the OS separators; a library path as it is', () => {
    expect(launchNoticeText(notice('codex-terminal-folder-omitted', { folder: 'D:/rules', items: [] }))).toBe(
      t('launch.codexTerminalFolderOmitted', { folder: 'D:\\rules' }),
    )
    expect(launchNoticeText(notice('builtin-unavailable', { path: 'built-in/presets/default.yaml', why: 'w' }))).toBe(
      t('launch.builtinUnavailable', { path: 'built-in/presets/default.yaml', why: 'w' }),
    )
  })

  it('escapes control characters in daemon values', () => {
    const text = launchNoticeText(notice('folder-listing-partial', { folder: 'D:/a\nb' }))
    expect(text).not.toContain('\n')
    expect(text).toContain('D:\\a\\x0ab')
  })
})

describe('launch-block reasons', () => {
  it('every block code has its own wording, translated', () => {
    for (const code of BLOCK_CODES) {
      const en = blockReasonText(broken(code))
      expect(en, code).not.toBe(t('launch.blockLine', { subject: 'team/x.yaml', reason: t('launch.blockUnknown', { code }) }))
      expect(en, code).not.toMatch(/undefined|\{\w+\}/)
      setLanguage('ko')
      expect(blockReasonText(broken(code)), code).not.toBe(en)
      setLanguage('en')
    }
  })

  it('an unknown block code still shows what it is about, with the code', () => {
    expect(blockReasonText(broken('a-newer-block'))).toBe(
      t('launch.blockLine', { subject: 'team/x.yaml', reason: t('launch.blockUnknown', { code: 'a-newer-block' }) }),
    )
  })

  it('places the args into the reason and the chain and line into the subject', () => {
    const row: ProblemRow = {
      kind: 'broken',
      item: 'team/p.yaml',
      via: ['team/outer.yaml', 'team/p.yaml'],
      code: 'yaml-syntax',
      args: { message: 'bad indent' },
      line: 7,
    }
    expect(blockReasonText(row)).toBe(
      t('launch.blockLine', {
        subject: t('launch.subjectViaLine', { subject: 'team/p.yaml', via: 'team/outer.yaml › team/p.yaml', line: '7' }),
        reason: t('launch.withDetail', { reason: t('launch.yamlSyntax'), detail: 'bad indent' }),
      }),
    )
    expect(blockReasonText(broken('command-line-too-long', { needed: 9000, limit: 8191 }, 'command-line:codex'))).toBe(
      t('launch.blockLine', {
        subject: t('launch.subjectCommandLine', { harness: 'codex' }),
        reason: t('launch.commandLineTooLong', { needed: '9000', limit: '8191' }),
      }),
    )
  })

  it('names the subject of each row kind', () => {
    expect(blockReasonText(broken('codex-working-folder-unsafe', { cwd: 'D:/w' }, 'working-folder:D:/w'))).toContain(
      t('launch.subjectWorkingFolder', { path: 'D:\\w' }),
    )
    const conflict: ProblemRow = {
      kind: 'conflict',
      items: [
        { item: 'team/a', via: [] },
        { item: 'folder:D:/b', via: [] },
      ],
      code: 'skill-name-conflict',
      args: { name: 'review' },
    }
    expect(blockReasonText(conflict)).toBe(
      t('launch.blockLine', {
        subject: `team/a, ${t('launch.subjectFolder', { path: 'D:\\b' })}`,
        reason: t('launch.skillNameConflict', { name: 'review' }),
      }),
    )
    const mount: ProblemRow = { kind: 'library_unavailable', code: 'library-unavailable', args: { mount: 'team', message: 'not a folder' } }
    expect(blockReasonText(mount)).toBe(
      t('launch.blockLine', {
        subject: t('launch.subjectMount', { mount: 'team' }),
        reason: t('launch.withDetail', { reason: t('launch.libraryUnavailable'), detail: t('launch.mountNotAFolder') }),
      }),
    )
  })

  // ADR-0583
  it('a working folder that is not there: missing or not a folder, its path once', () => {
    const line = (why: string) =>
      blockReasonText(broken('working-folder-not-found', { cwd: 'D:/work/app', why }, 'working-folder:D:/work/app'))
    const missing = rustConst(agentLaunchSource, 'STAT_MISSING')
    const notAFolder = rustConst(agentLaunchSource, 'STAT_NOT_A_FOLDER')
    expect(line(missing)).toBe('working folder D:\\work\\app: folder not found')
    expect(line(notAFolder)).toBe('working folder D:\\work\\app: not a folder')
    expect(line('a newer word')).toBe('working folder D:\\work\\app: folder not found or not a folder')
    setLanguage('ko')
    expect(line(missing)).toBe('작업 폴더 D:\\work\\app: 폴더를 찾을 수 없음') // hangul-ok
    expect(line(notAFolder)).toBe('작업 폴더 D:\\work\\app: 폴더가 아님') // hangul-ok
  })

  it("a folder that cannot be read names no cause — `why` is for the log", () => {
    expect(blockReasonText(broken('folder-unreadable', { path: 'D:/f', why: 'Access is denied.' }, 'folder:D:/f'))).not.toContain(
      'Access is denied.',
    )
  })
})

// ui-rules R50
describe('a launch-block reason in the tooltip of a tree row: why, then what it is about', () => {
  it('the working folder and a folder entry: the bare path, in both languages', () => {
    const working = broken('working-folder-not-found', { cwd: 'I:/demo/projA', why: 'missing' }, 'working-folder:I:/demo/projA')
    const entry: ProblemRow = { ...broken('folder-unreadable', {}, 'folder:D:/rules'), via: ['team/p.yaml'], line: 3 }
    expect(blockReasonTooltip(working)).toBe('Folder not found\nI:\\demo\\projA')
    expect(blockReasonTooltip(entry)).toBe('The folder cannot be read\nD:\\rules')
    setLanguage('ko')
    expect(blockReasonTooltip(working)).toBe('폴더를 찾을 수 없음\nI:\\demo\\projA') // hangul-ok
    expect(blockReasonTooltip(entry)).toBe('폴더를 읽을 수 없음\nD:\\rules') // hangul-ok
  })

  it('anything else: the subject the other lines have, with the presets it came through', () => {
    const item: ProblemRow = { ...broken('preset-cycle'), via: ['team/p.yaml'], line: 7 }
    expect(blockReasonTooltip(item)).toBe('The preset includes itself\nteam/x.yaml (via team/p.yaml, line 7)')
    const mount: ProblemRow = { kind: 'library_unavailable', code: 'library-unavailable', args: { mount: 'team', message: 'missing' } }
    expect(blockReasonTooltip(mount)).toBe('Cannot be read (missing)\nlibrary mount team')
  })

  it('every reason starts its line with a capital in English, but a file name keeps its own; Korean is left as it is', () => {
    for (const code of BLOCK_CODES) {
      expect(blockReasonTooltip(broken(code)), code).toMatch(code === 'hook-shape-invalid' ? /^hooks\.json / : /^[A-Z]/)
    }
    setLanguage('ko')
    expect(blockReasonTooltip(broken('codex-config-not-a-list')).startsWith(t('launch.codexConfigNotAList'))).toBe(true)
  })

  it('a control character in a path makes no line of its own', () => {
    expect(blockReasonTooltip(broken('folder-not-found', {}, 'folder:D:/a\nb')).split('\n')).toHaveLength(2)
  })
})

/** The value of the Rust string constant `name` in `source`. */
function rustConst(source: string, name: string): string {
  const found = source.match(new RegExp(`const ${name}: &str =\\s*"([^"]*)";`))
  if (found === null) throw new Error(`no const ${name}`)
  return found[1]
}

/** The values of the Rust string constants in `source` whose doc comment starts with `lead` (e.g. "Notice code:"). */
function documentedCodes(source: string, lead: RegExp): string[] {
  const codes: string[] = []
  const item = /((?:^[ \t]*\/\/.*\r?\n)+)(?:pub(?:\(crate\))? )?const [A-Z_]+: &str = "([^"]+)";/gm
  for (const [, comments, code] of source.matchAll(item)) {
    const doc = comments.split(/\r?\n/).find((line) => line.trimStart().startsWith('///'))
    if (doc !== undefined && lead.test(doc.trimStart().slice(3).trimStart())) codes.push(code)
  }
  return codes
}

/** The kebab-case values of every Rust string constant in `source` — for files that declare problem codes only. */
function kebabCodes(source: string): string[] {
  return [...source.matchAll(/const [A-Z_]+: &str = "([a-z]+(?:-[a-z]+)+)";/g)].map(([, code]) => code)
}

// A code the Rust side declares with no case in `launchText.ts` would fall back to the generic line silently.
describe('the codes the daemon declares', () => {
  it('every notice code constant (agent launch.rs) has its own case and a row above', () => {
    const codes = documentedCodes(agentLaunchSource, /^(Run notice|Notice) code:/)
    expect(codes.length).toBeGreaterThan(0)
    for (const code of codes) expect(launchTextSource, code).toContain(`case '${code}'`)
    expect(NOTICES.map((row) => row.code).sort()).toEqual([...codes].sort())
  })

  it('every problem code constant a launch block can carry has its own case and is in the list above', () => {
    const codes = [
      ...kebabCodes(resolveSource),
      ...kebabCodes(formatReadSource),
      ...kebabCodes(formatHooksSource),
      rustConst(formatModSource, 'YAML_SYNTAX'),
      rustConst(gateSource, 'NOT_FOUND'),
      rustConst(libraryLibSource, 'PATH_THROUGH_LINK'),
      rustConst(libraryLibSource, 'LIBRARY_UNAVAILABLE'),
      rustConst(libraryLaunchSource, 'LIBRARY_READ_FAILED'),
      rustConst(backendHooksSource, 'HOOK_PATH_UNSAFE'),
      rustConst(libraryCommandsSource, 'TAG_KEY_RENAMED'),
      rustConst(agentLaunchSource, 'AGENT_HARNESS_UNAVAILABLE'),
      rustConst(agentLaunchSource, 'WORKING_FOLDER_NOT_FOUND'),
      ...documentedCodes(hookAssemblySource, /^Problem code:/),
    ]
    expect(codes).toContain('codex-passthrough-hooks')
    for (const code of codes) {
      expect(launchTextSource, code).toContain(`case '${code}'`)
      expect(BLOCK_CODES, code).toContain(code)
    }
  })
})

// ADR-0364 · ADR-0420: two facts the wording must carry in both languages.
describe('facts the wording carries', () => {
  it('folder-listing-partial states the cap the daemon stops at', () => {
    const declared = agentLaunchSource.match(/pub const FOLDER_LISTING_CAP: usize = ([\d_]+);/)
    expect(declared).not.toBeNull()
    expect(FOLDER_LISTING_CAP).toBe(Number(declared![1].replace(/_/g, '')))
    const row = notice('folder-listing-partial', { folder: 'D:/big' })
    const cap = FOLDER_LISTING_CAP.toLocaleString('en-US')
    expect(launchNoticeText(row)).toContain(cap)
    setLanguage('ko')
    expect(launchNoticeText(row)).toContain(cap)
  })

  it("tag-key-renamed carries the daemon's repair hint, translated; a hint this build does not know as sent", () => {
    const fixes = libraryCommandsSource.match(/pub fn tag_key_fix[\s\S]*?true => "([^"]+)",\s*false => "([^"]+)",/)
    expect(fixes).not.toBeNull()
    expect([TAG_KEY_FIX_RENAME, TAG_KEY_FIX_REMOVE]).toEqual([fixes![1], fixes![2]])
    const row = (fix: string) => broken('tag-key-renamed', { list: 'skills', index: 0, key: 'backend', fix })
    expect(blockReasonText(row(TAG_KEY_FIX_RENAME))).toContain(t('launch.tagKeyFixRename'))
    expect(blockReasonText(row(TAG_KEY_FIX_REMOVE))).toContain(t('launch.tagKeyFixRemove'))
    setLanguage('ko')
    expect(blockReasonText(row(TAG_KEY_FIX_RENAME))).toContain(t('launch.tagKeyFixRename'))
    expect(blockReasonText(row(TAG_KEY_FIX_RENAME))).not.toContain(TAG_KEY_FIX_RENAME)
    expect(blockReasonText(row('a newer hint'))).toContain('a newer hint')
  })

  it('agent-harness-unavailable names the harness and why', () => {
    const text = blockReasonText(broken('agent-harness-unavailable', { harness: 'gemini', why: 'still loading' }, 'gemini'))
    expect(text).toContain('gemini')
    expect(text).toContain('still loading')
  })

  it('codex-passthrough-hooks says where the hooks line goes instead', () => {
    const advice = rustConst(hookAssemblySource, 'PASSTHROUGH_HOOKS_ADVICE')
    const rows = [broken('codex-passthrough-hooks', { arg: 'hooks.Stop=x', advice }), broken('codex-passthrough-hooks', {})]
    for (const row of rows) expect(blockReasonText(row)).toContain(advice)
    setLanguage('ko')
    for (const row of rows) {
      expect(blockReasonText(row)).toContain('훅 구성 요소') // hangul-ok
      expect(blockReasonText(row)).toContain('codex 설정 자산') // hangul-ok
    }
  })
})

// The fallbacks follow agent `launch.rs` `own_wording`: where it gives no wording of its own, the daemon's line shows.
describe('where the daemon falls back, so does the screen', () => {
  it('args that are not an object', () => {
    expect(launchNoticeText(notice('codex-terminal-omitted', null))).toBe(DAEMON_TEXT)
    expect(launchNoticeText(notice('codex-terminal-omitted', []))).toBe(DAEMON_TEXT)
    expect(launchNoticeText(notice('codex-terminal-omitted', {}))).toBe(t('launch.codexTerminalOmitted'))
  })

  it('a hook-left-off row names its subject by key: a hook that is not a string, or both keys, fall back', () => {
    const left = (args: Record<string, unknown>) => notice('codex-hooks-left-off', { event: 'Stop', why: 'event', ...args })
    expect(launchNoticeText(left({ hook: 5, source: 'team/s.yaml' }))).toBe(DAEMON_TEXT)
    expect(launchNoticeText(left({ hook: null }))).toBe(DAEMON_TEXT)
    expect(launchNoticeText(left({ hook: 'team/hooks/h', source: 'team/s.yaml' }))).toBe(DAEMON_TEXT)
    expect(launchNoticeText(left({ source: 'team/s.yaml' }))).toBe(
      t('launch.hooksLeftOffEvent', { event: 'Stop', from: 'team/s.yaml' }),
    )
  })

  it('a list that is null is not a list', () => {
    expect(launchNoticeText(notice('missing-item-skipped', { item: 'team/a.md', via: null }))).toBe(DAEMON_TEXT)
    expect(launchNoticeText(notice('folder-listing-skipped', { folder: 'D:/f', paths: null }))).toBe(DAEMON_TEXT)
    expect(launchNoticeText(notice('codex-terminal-folder-omitted', { folder: 'D:/f', items: null }))).toBe(DAEMON_TEXT)
  })
})
