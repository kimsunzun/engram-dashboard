import { describe, expect, it } from 'vitest'

import type { ProblemRow } from '../../api/busTypes'
import { folderItem, marksByRow, rowKey, severityOf, splitKey, stateProblem, targetsOf, worstInside } from './presetProblems'

const row = (over: Partial<ProblemRow>): ProblemRow => ({ kind: 'broken', code: 'yaml-syntax', args: {}, ...over })

describe('presetProblems — where a problem row lands in the editor', () => {
  it('missing and an absent mount (not registered, missing, not a folder) are skipped (⚠); broken, conflict and an unusable mount block (⛔)', () => {
    expect(severityOf(row({ kind: 'missing', code: 'not-found' }))).toBe('warning')
    expect(severityOf(row({ kind: 'library_unavailable', args: { mount: 'm', message: 'not registered' } }))).toBe('warning')
    expect(severityOf(row({ kind: 'library_unavailable', args: { mount: 'm', message: 'missing' } }))).toBe('warning')
    expect(severityOf(row({ kind: 'library_unavailable', args: { mount: 'm', message: 'not a folder' } }))).toBe('warning')
    expect(severityOf(row({ kind: 'library_unavailable', args: { mount: 'm', message: 'Access is denied. (os error 5)' } }))).toBe('blocking')
    expect(severityOf(row({ kind: 'broken' }))).toBe('blocking')
    expect(severityOf(row({ kind: 'conflict' }))).toBe('blocking')
  })

  it("a row's key drops the editor's own preset from via; a conflict names each item; a mount's row names none", () => {
    expect(targetsOf(row({ kind: 'missing', item: 'team/a.md', via: ['team/p.yaml'] }), 'team/p.yaml')).toEqual([rowKey([], 'team/a.md')])
    expect(targetsOf(row({ item: 'team/x.md', via: ['team/p.yaml', 'team/inner.yaml'] }), 'team/p.yaml')).toEqual([
      rowKey(['team/inner.yaml'], 'team/x.md'),
    ])
    expect(
      targetsOf(
        row({
          kind: 'conflict',
          items: [
            { item: 'team/s1', via: ['team/p.yaml'] },
            { item: 'team/s2', via: ['team/p.yaml', 'team/inner.yaml'] },
          ],
        }),
        'team/p.yaml',
      ),
    ).toEqual([rowKey([], 'team/s1'), rowKey(['team/inner.yaml'], 'team/s2')])
    expect(targetsOf(row({ kind: 'library_unavailable', args: { mount: 'm', message: 'x' } }), 'team/p.yaml')).toEqual([])
    expect(splitKey(rowKey(['a.yaml', 'b.yaml'], folderItem('D:/x')))).toEqual({ chain: ['a.yaml', 'b.yaml'], item: 'folder:D:/x' })
  })

  it("a preset row's inside mark is the worst of the rows under it at any depth, not its own", () => {
    const marks = marksByRow(
      [
        row({ kind: 'missing', item: 'team/x.md', via: ['p', 'team/inner.yaml'] }),
        row({ kind: 'broken', item: 'team/y.md', via: ['p', 'team/inner.yaml', 'team/deep.yaml'] }),
        row({ kind: 'broken', item: 'team/inner.yaml', via: ['p'] }),
        row({ kind: 'missing', item: 'team/z.md', via: ['p', 'team/other.yaml'] }),
      ],
      'p',
    )
    expect(worstInside(marks, rowKey([], 'team/inner.yaml'))).toBe('blocking')
    expect(worstInside(marks, rowKey([], 'team/other.yaml'))).toBe('warning')
    expect(worstInside(marks, rowKey(['team/inner.yaml'], 'team/deep.yaml'))).toBe('blocking')
    expect(worstInside(marks, rowKey([], 'team/a.md'))).toBeNull()
    expect(marks.get(rowKey([], 'team/inner.yaml'))).toHaveLength(1)
  })

  it("a row's own state becomes a problem row about it: not-found is missing, library-unavailable keeps its mount, the rest is broken", () => {
    expect(stateProblem({ code: 'not-found', args: { path: 'm/a.md' } }, 'm/a.md', ['p'])).toEqual({
      kind: 'missing',
      item: 'm/a.md',
      via: ['p'],
      code: 'not-found',
      args: { path: 'm/a.md' },
      line: null,
    })
    expect(stateProblem({ code: 'library-unavailable', args: { mount: 'm', message: 'x' } }, 'm/a.md', []).kind).toBe('library_unavailable')
    expect(stateProblem({ code: 'yaml-syntax', args: {}, line: 3 }, 'm/a.md', []).kind).toBe('broken')
  })
})
