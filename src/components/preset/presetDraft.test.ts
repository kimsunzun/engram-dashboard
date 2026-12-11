import { describe, expect, it } from 'vitest'

import {
  applyEdit,
  canRedo,
  canUndo,
  createDraft,
  currentId,
  currentLists,
  entryArgs,
  isDirty,
  listsOf,
  loaded,
  markSaved,
  redo,
  undo,
  type DraftLists,
  type PresetDraft,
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

const paths = (d: PresetDraft, section: keyof DraftLists) => currentLists(d)[section].map(x => x.path)

describe('presetDraft — the in-memory draft with undo and the saved marker', () => {
  it('starts from preset.get as the saved snapshot, nothing to undo or redo; a missing backend reads as every backend', () => {
    const read = {
      presets: [],
      instructions: [{ path: 'team/a.md', line: 3 }],
      skills: [{ path: 'team/review', backend: 'claude', line: 4 }],
      hooks: [{ path: 'team/h', backend: null, line: 5 }],
      settings: [],
      folders: [{ path: 'D:/docs', line: 6, status: 'ok' }],
    }
    const d = createDraft('team/p.yaml', listsOf(read))
    expect(currentLists(d)).toEqual({
      presets: [],
      instructions: [e('team/a.md')],
      skills: [e('team/review', 'claude')],
      hooks: [e('team/h')],
      settings: [],
      folders: [e('D:/docs')],
    })
    expect([isDirty(d), canUndo(d), canRedo(d)]).toEqual([false, false, false])
  })

  it('add puts the entries after the anchor, else at the end, skips a path already listed and drops a tag where none is taken', () => {
    let d = createDraft('p', lists())
    d = applyEdit(d, { type: 'add', section: 'instructions', entries: [e('team/x.md'), e('team/a.md')], after: 'team/a.md' })
    expect(paths(d, 'instructions')).toEqual(['team/a.md', 'team/x.md', 'team/b.md'])
    d = applyEdit(d, { type: 'add', section: 'instructions', entries: [e('team/y.md')], after: 'team/gone.md' })
    expect(paths(d, 'instructions')).toEqual(['team/a.md', 'team/x.md', 'team/b.md', 'team/y.md'])
    d = applyEdit(d, { type: 'add', section: 'settings', entries: [e('team/t.yaml', 'codex')] })
    expect(currentLists(d).settings[1]).toEqual(e('team/t.yaml'))
    d = applyEdit(d, { type: 'add', section: 'skills', entries: [e('team/lint', 'claude')] })
    expect(currentLists(d).skills[1]).toEqual(e('team/lint', 'claude'))
  })

  it('remove, move and setTag change one entry each; every edit is one undo step, and redo walks forward again', () => {
    const start = createDraft('p', lists())
    const removed = applyEdit(start, { type: 'remove', section: 'instructions', index: 0 })
    expect(paths(removed, 'instructions')).toEqual(['team/b.md'])
    const moved = applyEdit(start, { type: 'move', section: 'instructions', from: 1, to: 0 })
    expect(paths(moved, 'instructions')).toEqual(['team/b.md', 'team/a.md'])
    const tagged = applyEdit(moved, { type: 'setTag', section: 'skills', index: 0, backend: null })
    expect(currentLists(tagged).skills).toEqual([e('team/review')])
    const back = undo(tagged)
    expect(currentLists(back).skills).toEqual([e('team/review', 'codex')])
    expect(paths(undo(back), 'instructions')).toEqual(['team/a.md', 'team/b.md'])
    expect(canUndo(undo(back))).toBe(false)
    expect(currentLists(redo(back))).toEqual(currentLists(tagged))
  })

  it('an edit that changes nothing adds no undo step', () => {
    const d = createDraft('p', lists())
    expect(applyEdit(d, { type: 'add', section: 'instructions', entries: [e('team/a.md')] })).toBe(d)
  })

  it('the ● follows the saved snapshot: a save marks it, an undo past it brings the ● back, a redo to it clears it', () => {
    let d = applyEdit(createDraft('p', lists()), { type: 'remove', section: 'presets', index: 0 })
    expect(isDirty(d)).toBe(true)
    d = markSaved(d, currentId(d))
    expect(isDirty(d)).toBe(false)
    d = undo(d)
    expect(isDirty(d)).toBe(true)
    d = redo(d)
    expect(isDirty(d)).toBe(false)
  })

  it('a save whose snapshot is no longer shown (an edit came after it) keeps the ●; undoing back to that snapshot clears it', () => {
    let d = applyEdit(createDraft('p', lists()), { type: 'remove', section: 'presets', index: 0 })
    const sent = currentId(d)
    d = applyEdit(d, { type: 'remove', section: 'settings', index: 0 })
    d = markSaved(d, sent)
    expect(isDirty(d)).toBe(true)
    expect(isDirty(undo(d))).toBe(false)
  })

  it('an edit after an undo cuts the redo tail; a saved snapshot cut off leaves no clean point', () => {
    let d = applyEdit(createDraft('p', lists()), { type: 'remove', section: 'presets', index: 0 })
    d = markSaved(d, currentId(d))
    const cutId = currentId(d)
    d = applyEdit(undo(d), { type: 'remove', section: 'settings', index: 0 })
    expect(canRedo(d)).toBe(false)
    expect(isDirty(d)).toBe(true)
    expect(isDirty(undo(d))).toBe(true)
    expect(isDirty(markSaved(undo(d), cutId))).toBe(true)
  })

  it('applyPathMap rewrites every snapshot, keeps the first place of a path, drops removed paths and re-keys the save target', () => {
    let d = createDraft('team/p.yaml', lists({ instructions: [e('team/a.md'), e('team/b.md'), e('team/gone.md')] }))
    const clean = currentId(d)
    d = applyEdit(d, { type: 'remove', section: 'settings', index: 0 })
    d = applyEdit(d, {
      type: 'applyPathMap',
      map: { 'team/a.md': 'team/b.md', 'team/p.yaml': 'team/q.yaml' },
      removed: ['team/gone.md'],
    })
    expect(d.path).toBe('team/q.yaml')
    expect(paths(d, 'instructions')).toEqual(['team/b.md'])
    expect(paths(undo(d), 'instructions')).toEqual(['team/b.md'])
    // The saved snapshot (the first) is still the clean point — the reply rewrote the file the same way.
    expect(isDirty(undo(d))).toBe(false)
    // A save sent before the rewrite names an id the draft no longer has.
    expect(markSaved(d, clean).savedId).toBeNull()
  })

  it('loaded starts the draft, starts afresh when a clean draft meets other lists, keeps it when the same or when unsaved', () => {
    const first = loaded(null, 'p', lists())
    expect(currentLists(first)).toEqual(lists())
    const edited = applyEdit(first, { type: 'remove', section: 'presets', index: 0 })
    const saved = markSaved(edited, currentId(edited))
    expect(loaded(saved, 'p', currentLists(saved))).toBe(saved)
    const outside = loaded(saved, 'p', lists({ hooks: [e('team/h')] }))
    expect(paths(outside, 'hooks')).toEqual(['team/h'])
    expect(canUndo(outside)).toBe(false)
    expect(loaded(edited, 'p', lists({ hooks: [e('team/h')] }))).toBe(edited)
  })

  it('entryArgs sends a tag only for instructions, skills and hooks, and folders as plain paths', () => {
    expect(entryArgs(lists({ hooks: [e('team/h', 'claude')] }))).toEqual({
      presets: [{ path: 'team/inner.yaml' }],
      instructions: [
        { path: 'team/a.md', backend: null },
        { path: 'team/b.md', backend: null },
      ],
      skills: [{ path: 'team/review', backend: 'codex' }],
      hooks: [{ path: 'team/h', backend: 'claude' }],
      settings: [{ path: 'team/s.yaml' }],
      folders: ['D:/docs'],
    })
  })
})
