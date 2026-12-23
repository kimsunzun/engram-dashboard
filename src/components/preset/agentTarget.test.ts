import { describe, expect, it } from 'vitest'

import type { LaunchNoticeRow, ProblemRow } from '../../api/busTypes'
import { agentLevelRows, exclusionReason, folderStatusMarks, omissionKeys, omissionNotices, omissionOf } from './agentTarget'
import type { DraftLists } from './presetDraft'
import { folderItem, rowKey } from './presetProblems'

const row = (item: string): ProblemRow => ({ kind: 'broken', item, via: [], code: 'x', args: {} })

describe('agentTarget — the agent-level launch check rows', () => {
  it('keeps the working-folder and command-line rows only', () => {
    const rows = [row('team/a.md'), row('working-folder:D:/w'), row('command-line:codex'), row('folder:D:/f')]
    expect(agentLevelRows(rows).map(r => r.item)).toEqual(['working-folder:D:/w', 'command-line:codex'])
  })
})

describe('agentTarget — the codex terminal omissions', () => {
  const omitted: LaunchNoticeRow = {
    code: 'codex-terminal-omitted',
    args: { instructions: ['team/rules.md'], skills: ['alpha'], skill_paths: ['team/skills/alpha-folder'] },
    text: 'x',
  }
  const folder: LaunchNoticeRow = { code: 'codex-terminal-folder-omitted', args: { folder: 'D:/docs', items: ['a.md'] }, text: 'y' }
  const other: LaunchNoticeRow = { code: 'codex-same-name-skills', args: { name: 'a', paths: ['p'] }, text: 'z' }

  it('only the two omission codes become problem lines', () => {
    expect(omissionNotices([omitted, other, folder])).toEqual([omitted, folder])
  })

  // ADR-0503 d4: a skill's name need not be its folder's — the row is matched by its library path, never by its name.
  it('names instruction rows by path, skill rows by library path and a folder entry by its path', () => {
    const note = omissionOf([omitted, folder])
    expect(note('instructions', { path: 'team/rules.md', backend: null })).not.toBeNull()
    expect(note('instructions', { path: 'team/other.md', backend: null })).toBeNull()
    expect(note('skills', { path: 'team/skills/alpha-folder', backend: null })).not.toBeNull()
    expect(note('skills', { path: 'team/skills/alpha', backend: null })).toBeNull()
    expect(note('folders', { path: 'D:/docs', backend: null })).not.toBeNull()
    expect(note('presets', { path: 'team/rules.md', backend: null })).toBeNull()
  })
})

describe('agentTarget — intended exclusions', () => {
  it('dims a row tagged for another backend, not a row for every backend or for this one', () => {
    expect(exclusionReason({ path: 'a', backend: 'claude' }, 'codex')).toBe('claude only — not loaded for this agent (codex)')
    expect(exclusionReason({ path: 'a', backend: null }, 'codex')).toBeNull()
    expect(exclusionReason({ path: 'a', backend: 'codex' }, 'codex')).toBeNull()
  })

  // ADR-0503 d5
  it('dims a settings row whose file has fields only for other backends — either way round — with its own reason', () => {
    expect(exclusionReason({ path: 's', backend: null, fields: ['claude'] }, 'codex')).toBe(
      'claude settings only — not loaded for this agent (codex)',
    )
    expect(exclusionReason({ path: 's', backend: null, fields: ['codex', 'gemini'] }, 'claude')).toBe(
      'codex, gemini settings only — not loaded for this agent (claude)',
    )
    expect(exclusionReason({ path: 's', backend: null, fields: ['claude', 'codex'] }, 'codex')).toBeNull()
    expect(exclusionReason({ path: 's', backend: null, fields: ['Codex'] }, 'codex')).toBeNull()
    expect(exclusionReason({ path: 's', backend: null, fields: [] }, 'codex')).toBeNull()
    expect(exclusionReason({ path: 's', backend: null }, 'codex')).toBeNull()
  })
})

describe('agentTarget — folder entry marks from their stat', () => {
  const via = ['team/p.yaml']
  it('⚠ for a missing folder, ⛔ for an unreadable one, nothing for ok and for a row a problem already names', () => {
    const named = new Map([[rowKey(via, folderItem('D:/named')), []]])
    const marks = folderStatusMarks(
      [
        { path: 'D:/gone', via, line: 1, status: 'missing' },
        { path: 'D:/locked', via, line: 2, status: 'unreadable', status_why: 'access denied' },
        { path: 'D:/fine', via, line: 3, status: 'ok' },
        { path: 'D:/named', via, line: 4, status: 'missing' },
      ],
      named,
    )
    expect([...marks.keys()]).toEqual([rowKey(via, folderItem('D:/gone')), rowKey(via, folderItem('D:/locked'))])
    expect(marks.get(rowKey(via, folderItem('D:/gone')))![0]).toMatchObject({ kind: 'missing', code: 'folder-not-found' })
    expect(marks.get(rowKey(via, folderItem('D:/locked')))![0]).toMatchObject({ kind: 'broken', code: 'folder-unreadable' })
  })
})

describe('agentTarget — the walk to the rows an omission names', () => {
  const lists = (over: Partial<Record<keyof DraftLists, (string | { path: string; backend: string })[]>>): DraftLists => {
    const entries = (rows: (string | { path: string; backend: string })[] = []) =>
      rows.map(r => (typeof r === 'string' ? { path: r, backend: null } : r))
    return {
      presets: entries(over.presets),
      instructions: entries(over.instructions),
      skills: entries(over.skills),
      hooks: entries(over.hooks),
      settings: entries(over.settings),
      folders: entries(over.folders),
    }
  }
  const named = (path: string) => (_section: unknown, entry: { path: string }) => (entry.path === path ? 'omitted' : null)

  it('a preset shared by two paths is walked once, its rows marked at its first place only (a diamond)', () => {
    const graph: Record<string, DraftLists> = {
      'a.yaml': lists({ presets: ['b.yaml', 'c.yaml'] }),
      'b.yaml': lists({ presets: ['d.yaml'] }),
      'c.yaml': lists({ presets: ['d.yaml'] }),
      'd.yaml': lists({ instructions: ['x.md'] }),
    }
    const read: string[] = []
    const walked = omissionKeys(['a.yaml'], p => (read.push(p), graph[p]), named('x.md'), 'codex')
    expect([...walked.keys]).toEqual([[rowKey(['a.yaml', 'b.yaml', 'd.yaml'], 'x.md'), 'omitted']])
    expect(walked.reached).toEqual(['a.yaml', 'b.yaml', 'd.yaml', 'c.yaml'])
    expect(read).toEqual(['a.yaml', 'b.yaml', 'd.yaml', 'c.yaml'])
  })

  it('stacked diamonds cost one visit per preset, not one per path', () => {
    const layers = 24
    const graph: Record<string, DraftLists> = {}
    for (let i = 0; i < layers; i++) {
      const next = i + 1 < layers ? [`${i + 1}a`, `${i + 1}b`] : []
      graph[`${i}a`] = lists({ presets: next, instructions: ['x.md'] })
      graph[`${i}b`] = lists({ presets: next, instructions: ['x.md'] })
    }
    let reads = 0
    const walked = omissionKeys(['0a'], p => (reads++, graph[p]), named('x.md'), 'codex')
    expect(reads).toBe(2 * layers - 1)
    expect(walked.keys.size).toBe(1)
  })

  it("an item's first place is the daemon's: nested presets first, then the preset's own lists; an exclusion takes no place", () => {
    const graph: Record<string, DraftLists> = {
      'a.yaml': lists({ presets: ['b.yaml'], instructions: ['x.md'], skills: ['s/y'] }),
      'b.yaml': lists({ instructions: ['x.md'], skills: [{ path: 's/y', backend: 'claude' }] }),
    }
    const omitted = (_section: unknown, entry: { path: string }) => (entry.path === 'x.md' || entry.path === 's/y' ? 'omitted' : null)
    const walked = omissionKeys(['a.yaml'], p => graph[p], omitted, 'codex')
    expect([...walked.keys.keys()]).toEqual([rowKey(['a.yaml', 'b.yaml'], 'x.md'), rowKey(['a.yaml'], 's/y')])
  })

  it('a preset not read yet is reached but not walked; a cycle stops at the preset already entered', () => {
    const graph: Record<string, DraftLists | undefined> = {
      'a.yaml': lists({ presets: ['b.yaml', 'a.yaml', 'u.yaml'] }),
      'b.yaml': lists({ presets: ['a.yaml'], instructions: ['x.md'] }),
    }
    const walked = omissionKeys(['a.yaml'], p => graph[p], named('x.md'), 'codex')
    expect(walked.reached).toEqual(['a.yaml', 'b.yaml', 'u.yaml'])
    expect([...walked.keys.keys()]).toEqual([rowKey(['a.yaml', 'b.yaml'], 'x.md')])
  })
})
