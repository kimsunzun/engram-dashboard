import { describe, expect, it } from 'vitest'

import type { DraftSnapshot } from '../../api/presetDrafts'
import {
  applyEdit,
  applyMap,
  canRedo,
  canUndo,
  checkArgs,
  emptyView,
  entryArgs,
  isDirty,
  listsFromWire,
  listsOf,
  mapLists,
  redo,
  sameJson,
  shownLists,
  takeEntry,
  undo,
  type DraftLists,
  type ViewDraft,
} from './presetDraft'

const e = (path: string, backend: string | null = null) => ({ path, backend })

function lists(over: Partial<DraftLists> = {}): DraftLists {
  return {
    presets: [e('team/inner.yaml')],
    instructions: [e('team/a.md'), e('team/b.md')],
    skills: [e('team/review', 'codex')],
    hooks: [],
    settings: [e('team/s.yaml')],
    folders: [e('D:/docs')],
    ...over,
  }
}

function entry(rev: number, current: DraftLists | null, baseline: DraftLists | null = current, over: Partial<DraftSnapshot> = {}): DraftSnapshot {
  return {
    daemon_id: 'd',
    path: 'p',
    rev,
    current: current && entryArgs(current),
    baseline: baseline && entryArgs(baseline),
    base_rev: 'r1',
    dirty: false,
    saving: false,
    baseline_unknown: false,
    ...over,
  }
}

/** A view loaded from the shell with `lists` as both current and baseline. */
const loadedView = (start: DraftLists = lists()): ViewDraft => takeEntry(emptyView('p'), entry(1, start))
const paths = (v: ViewDraft, section: keyof DraftLists) => shownLists(v)![section].map(x => x.path)

describe('presetDraft — one view of the shared draft', () => {
  it('reads preset.get rows; a missing backend reads as every backend', () => {
    const read = {
      presets: [],
      instructions: [{ path: 'team/a.md', line: 3 }],
      skills: [{ path: 'team/review', harness: 'claude', line: 4 }],
      hooks: [{ path: 'team/h', harness: null, line: 5 }],
      settings: [],
      folders: [{ path: 'D:/docs', line: 6, status: 'ok' }],
    }
    expect(listsOf(read)).toEqual({
      presets: [],
      instructions: [e('team/a.md')],
      skills: [e('team/review', 'claude')],
      hooks: [e('team/h')],
      settings: [],
      folders: [e('D:/docs')],
    })
  })

  it('a view is not loaded until an entry with lists comes; the first one is its only step, clean, nothing to undo or redo', () => {
    expect(shownLists(emptyView('p'))).toBeNull()
    expect(takeEntry(emptyView('p'), entry(1, null, null)).history).toEqual([])
    const v = loadedView()
    expect(shownLists(v)).toEqual(lists())
    expect([isDirty(v), canUndo(v), canRedo(v)]).toEqual([false, false, false])
  })

  it('add puts the entries after the anchor, else at the end, skips a path already listed and drops a tag where none is taken', () => {
    let v = loadedView()
    v = applyEdit(v, { type: 'add', section: 'instructions', entries: [e('team/x.md'), e('team/a.md')], after: 'team/a.md' })
    expect(paths(v, 'instructions')).toEqual(['team/a.md', 'team/x.md', 'team/b.md'])
    v = applyEdit(v, { type: 'add', section: 'instructions', entries: [e('team/y.md')], after: 'team/gone.md' })
    expect(paths(v, 'instructions')).toEqual(['team/a.md', 'team/x.md', 'team/b.md', 'team/y.md'])
    v = applyEdit(v, { type: 'add', section: 'settings', entries: [e('team/t.yaml', 'codex')] })
    expect(shownLists(v)!.settings[1]).toEqual(e('team/t.yaml'))
    v = applyEdit(v, { type: 'add', section: 'skills', entries: [e('team/lint', 'claude')] })
    expect(shownLists(v)!.skills[1]).toEqual(e('team/lint', 'claude'))
  })

  it('remove, move and setTag change one entry each; every edit is one undo step, and redo walks forward again', () => {
    const start = loadedView()
    const removed = applyEdit(start, { type: 'remove', section: 'instructions', index: 0 })
    expect(paths(removed, 'instructions')).toEqual(['team/b.md'])
    const moved = applyEdit(start, { type: 'move', section: 'instructions', from: 1, to: 0 })
    expect(paths(moved, 'instructions')).toEqual(['team/b.md', 'team/a.md'])
    const tagged = applyEdit(moved, { type: 'setTag', section: 'skills', index: 0, backend: null })
    expect(shownLists(tagged)!.skills).toEqual([e('team/review')])
    const back = undo(tagged)
    expect(shownLists(back)!.skills).toEqual([e('team/review', 'codex')])
    expect(paths(undo(back), 'instructions')).toEqual(['team/a.md', 'team/b.md'])
    expect(canUndo(undo(back))).toBe(false)
    expect(shownLists(redo(back))).toEqual(shownLists(tagged))
  })

  it('an edit that changes nothing adds no undo step, and a view not loaded takes no edit', () => {
    const v = loadedView()
    expect(applyEdit(v, { type: 'add', section: 'instructions', entries: [e('team/a.md')] })).toBe(v)
    const empty = emptyView('p')
    expect(applyEdit(empty, { type: 'remove', section: 'presets', index: 0 })).toBe(empty)
  })

  it('● = the lists shown differ from the shell baseline by JSON equality; an undo back to it clears it, a redo brings it back', () => {
    let v = applyEdit(loadedView(), { type: 'remove', section: 'presets', index: 0 })
    expect(isDirty(v)).toBe(true)
    v = undo(v)
    expect(isDirty(v)).toBe(false)
    expect(isDirty(redo(v))).toBe(true)
  })

  it('the JSON comparison ignores the order of object fields, as the shell compares maps', () => {
    expect(sameJson({ a: [1, { x: 1, y: null }], b: 'z' }, { b: 'z', a: [1, { y: null, x: 1 }] })).toBe(true)
    expect(sameJson({ a: [1, 2] }, { a: [2, 1] })).toBe(false)
    expect(sameJson({ a: null }, {})).toBe(false)
    const v = takeEntry(emptyView('p'), {
      ...entry(1, lists()),
      baseline: { ...Object.fromEntries(Object.entries(entryArgs(lists())).reverse()) },
    })
    expect(isDirty(v)).toBe(false)
  })

  it('an entry above the view rev is a new step of the history — undo steps back through what the view showed, mirrored ones included', () => {
    let v = loadedView()
    const other = lists({ hooks: [e('team/h')] })
    v = takeEntry(v, entry(5, other, lists(), { saving: true }))
    expect(v.rev).toBe(5)
    expect(shownLists(v)).toEqual(other)
    expect(v.saving).toBe(true)
    expect(isDirty(v)).toBe(true)
    expect(shownLists(undo(v))).toEqual(lists())
    // A mirrored entry after an undo cuts the redo tail, as an edit does.
    const after = takeEntry(undo(v), entry(6, lists({ skills: [] }), lists()))
    expect(canRedo(after)).toBe(false)
    expect(after.history).toHaveLength(2)
  })

  it('an entry not above the view rev brings no lists; at the same rev it still brings saving and baseline_unknown', () => {
    const v = takeEntry(loadedView(), entry(5, lists({ hooks: [e('team/h')] })))
    expect(takeEntry(v, entry(4, lists({ skills: [] })))).toBe(v)
    const same = takeEntry(v, entry(5, lists({ skills: [] }), lists(), { saving: true, baseline_unknown: true }))
    expect(shownLists(same)).toEqual(shownLists(v))
    expect([same.saving, same.baselineUnknown]).toEqual([true, true])
  })

  it('keepLists (an edit not written yet will win) takes the newer baseline and rev but not the lists', () => {
    const edited = applyEdit(loadedView(), { type: 'remove', section: 'presets', index: 0 })
    const v = takeEntry(edited, entry(9, lists({ skills: [] }), lists({ skills: [] })), true)
    expect(v.rev).toBe(9)
    expect(shownLists(v)).toEqual(shownLists(edited))
    expect(v.baseline).toEqual(entryArgs(lists({ skills: [] })))
  })

  it('an equal entry adds no step', () => {
    const v = loadedView()
    expect(takeEntry(v, entry(3, lists())).history).toHaveLength(1)
  })

  it('the check sends only the lists that differ from the baseline; every list while it is not known (ADR-0523)', () => {
    let v = loadedView(lists({ hooks: [e('team/h', 'claude')] }))
    expect(checkArgs(v)).toEqual({ path: 'p' })
    v = applyEdit(v, { type: 'remove', section: 'instructions', index: 0 })
    expect(checkArgs(v)).toEqual({ path: 'p', instructions: [{ path: 'team/b.md', harness: null }] })
    v = applyEdit(v, { type: 'setTag', section: 'hooks', index: 0, backend: null })
    v = applyEdit(v, { type: 'remove', section: 'folders', index: 0 })
    expect(checkArgs(v)).toEqual({
      path: 'p',
      instructions: [{ path: 'team/b.md', harness: null }],
      hooks: [{ path: 'team/h', harness: null }],
      folders: [],
    })
    v = undo(undo(undo(v)))
    expect(checkArgs(v)).toEqual({ path: 'p' })
    expect(Object.keys(checkArgs({ ...v, baseline: null })!).sort()).toEqual(['folders', 'hooks', 'instructions', 'path', 'presets', 'settings', 'skills'])
    expect(checkArgs(emptyView('p'))).toBeNull()
  })

  // ADR-0525: the shell projects a viewless draft's read onto the first stored item of each list — one shape per list.
  it('entryArgs keeps one item shape per list: {path, harness} in tagged lists (null included), {path} in the others, folders as strings', () => {
    expect(entryArgs(lists({ hooks: [e('team/h', 'claude')], instructions: [e('team/a.md'), e('team/b.md', 'codex')] }))).toEqual({
      presets: [{ path: 'team/inner.yaml' }],
      instructions: [
        { path: 'team/a.md', harness: null },
        { path: 'team/b.md', harness: 'codex' },
      ],
      skills: [{ path: 'team/review', harness: 'codex' }],
      hooks: [{ path: 'team/h', harness: 'claude' }],
      settings: [{ path: 'team/s.yaml' }],
      folders: ['D:/docs'],
    })
  })

  it('listsFromWire reads back what entryArgs wrote', () => {
    const start = lists({ hooks: [e('team/h', 'claude')] })
    expect(listsFromWire(entryArgs(start))).toEqual(start)
    expect(listsFromWire({})).toEqual({ presets: [], instructions: [], skills: [], hooks: [], settings: [], folders: [] })
  })

  // ADR-0503 d5: the fields of a settings row ride the read for the agent target's dim; they are no edit and never sent.
  it("a settings row keeps preset.get's field names, and they are left out of the wire shape", () => {
    const got = listsOf({
      presets: [],
      instructions: [{ path: 'team/a.md', line: 3, fields: null }],
      skills: [],
      hooks: [],
      settings: [
        { path: 'team/s.yaml', line: 4, fields: ['claude'] },
        { path: 'team/gone.yaml', line: 5, fields: null },
      ],
      folders: [],
    })
    expect(got.settings).toStrictEqual([{ path: 'team/s.yaml', backend: null, fields: ['claude'] }, { path: 'team/gone.yaml', backend: null }])
    expect(got.instructions).toStrictEqual([{ path: 'team/a.md', backend: null }])
    expect(entryArgs(got).settings).toStrictEqual([{ path: 'team/s.yaml' }, { path: 'team/gone.yaml' }])
  })
})

// The fixtures of the shell's own tests (`src-tauri/src/preset_drafts/tests.rs` — Structural replies), so the two rules stay one.
describe('presetDraft — mapLists follows the shell\'s rewrite rule (rewrite.rs rewrite_lists)', () => {
  const row = (from: string, to: string, exact: boolean) => ({ from, to, exact })
  const skills = (...p: string[]) => lists({ presets: [], instructions: [], skills: p.map(x => e(x)), settings: [], folders: [] })
  const skillPaths = (l: DraftLists) => l.skills.map(x => x.path)

  it('rows apply in reply order, and exact: false maps what lies under by whole names', () => {
    const out = mapLists(
      skills('lib/a/one', 'lib/a/two/x', 'lib/ab', 'lib/z'),
      [row('lib/a', 'lib/b', false), row('lib/b/one', 'lib/c', true), row('lib/z', 'lib/y', true)],
      [],
      [],
    )
    expect(skillPaths(out)).toEqual(['lib/c', 'lib/b/two/x', 'lib/ab', 'lib/y'])
  })

  it('an exact row maps only the path itself', () => {
    expect(skillPaths(mapLists(skills('lib/a', 'lib/a/inner'), [row('lib/a', 'lib/b', true)], [], []))).toEqual(['lib/b', 'lib/a/inner'])
  })

  it('folder strings are left alone', () => {
    const start = lists({ skills: [e('lib/a/s')], folders: [e('lib/a'), e('lib/a/x')] })
    const out = mapLists(start, [row('lib/a', 'lib/b', false)], ['lib/a'], [])
    expect(out.folders).toEqual([e('lib/a'), e('lib/a/x')])
  })

  it('two same paths in a rewritten list keep the first place', () => {
    expect(skillPaths(mapLists(skills('lib/new', 'lib/x', 'lib/old'), [row('lib/old', 'lib/new', true)], [], []))).toEqual(['lib/new', 'lib/x'])
  })

  it('a list the rewrite does not touch keeps its duplicates', () => {
    const start = lists({ skills: [e('lib/s'), e('lib/s')], presets: [e('lib/old')] })
    const out = mapLists(start, [row('lib/old', 'lib/new', true)], [], [])
    expect(skillPaths(out)).toEqual(['lib/s', 'lib/s'])
    expect(out.presets).toEqual([e('lib/new')])
  })

  it('items equal to or under a removed path go', () => {
    expect(skillPaths(mapLists(skills('lib/gone', 'lib/gone/inner', 'lib/gone2', 'lib/kept'), [], ['lib/gone'], []))).toEqual(['lib/gone2', 'lib/kept'])
  })

  it('an item equal to a removedExact path goes, what lies under it stays', () => {
    const start = skills('LIB/Gone', 'lib/gone/inner', 'lib/gone2')
    expect(skillPaths(mapLists(start, [], [], ['lib/gone']))).toEqual(['lib/gone/inner', 'lib/gone2'])
    // Judged on the path it had too: the rows would have taken it along.
    expect(skillPaths(mapLists(start, [row('lib/gone', 'lib/new', false)], [], ['lib/gone']))).toEqual(['lib/new/inner', 'lib/gone2'])
  })

  it('a removed item is judged on the path it had, before the rows map it', () => {
    expect(skillPaths(mapLists(skills('lib/a/s', 'lib/b/t'), [row('lib/b', 'lib/a', false)], ['lib/a'], []))).toEqual(['lib/a/t'])
  })

  it('paths compare by the daemon\'s path identity (case folded); a tag stays with its row', () => {
    const start = lists({ presets: [], instructions: [], settings: [], folders: [], skills: [e('LIB/A/one', 'codex'), e('lib/b')] })
    const out = mapLists(start, [row('lib/a', 'lib/b', false)], [], [])
    expect(out.skills).toEqual([e('lib/b/one', 'codex'), e('lib/b')])
    expect(skillPaths(mapLists(skills('Lib/X', 'lib/y'), [row('lib/x', 'lib/y', true)], [], []))).toEqual(['lib/y'])
  })

  it('nothing to change answers the same lists', () => {
    const start = skills('lib/a')
    expect(mapLists(start, [row('lib/z', 'lib/y', false)], ['lib/q'], [])).toBe(start)
  })

  it('applyMap rewrites every snapshot of the history, so an undo never writes an old path back, and follows a moved key', () => {
    let v = loadedView(lists({ instructions: [e('team/a.md'), e('team/b.md')] }))
    v = applyEdit(v, { type: 'remove', section: 'settings', index: 0 })
    v = applyMap(v, {
      mapping: [row('team/a.md', 'team/z.md', true)],
      removed: [],
      removed_exact: [],
      moved: [{ from: 'P', to: 'q' }],
    })
    expect(v.path).toBe('q')
    expect(paths(v, 'instructions')).toEqual(['team/z.md', 'team/b.md'])
    expect(paths(undo(v), 'instructions')).toEqual(['team/z.md', 'team/b.md'])
  })
})
