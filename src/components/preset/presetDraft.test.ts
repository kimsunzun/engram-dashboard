import { describe, expect, it } from 'vitest'

import {
  applyEdit,
  bound,
  canRedo,
  checkArgs,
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
  saveArgs,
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
    d = markSaved(d, currentId(d), checkArgs(d))
    expect(isDirty(d)).toBe(false)
    d = undo(d)
    expect(isDirty(d)).toBe(true)
    d = redo(d)
    expect(isDirty(d)).toBe(false)
  })

  it('a save whose snapshot is no longer shown (an edit came after it) keeps the ●; undoing back to that snapshot clears it', () => {
    let d = applyEdit(createDraft('p', lists()), { type: 'remove', section: 'presets', index: 0 })
    const sent = currentId(d)
    const sentArgs = checkArgs(d)
    d = applyEdit(d, { type: 'remove', section: 'settings', index: 0 })
    d = markSaved(d, sent, sentArgs)
    expect(isDirty(d)).toBe(true)
    expect(isDirty(undo(d))).toBe(false)
  })

  it('an edit after an undo cuts the redo tail; a saved snapshot cut off leaves no clean point', () => {
    let d = applyEdit(createDraft('p', lists()), { type: 'remove', section: 'presets', index: 0 })
    const cutArgs = checkArgs(d)
    d = markSaved(d, currentId(d), cutArgs)
    const cutId = currentId(d)
    d = applyEdit(undo(d), { type: 'remove', section: 'settings', index: 0 })
    expect(canRedo(d)).toBe(false)
    expect(isDirty(d)).toBe(true)
    expect(isDirty(undo(d))).toBe(true)
    expect(isDirty(markSaved(undo(d), cutId, cutArgs))).toBe(true)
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
    expect(markSaved(d, clean, { path: 'team/p.yaml' }).savedId).toBeNull()
  })

  it('loaded starts the draft, starts afresh when a clean draft meets other lists, keeps it when the same, keeps unsaved edits', () => {
    const first = loaded(null, 'p', lists())
    expect(currentLists(first)).toEqual(lists())
    const edited = applyEdit(first, { type: 'remove', section: 'presets', index: 0 })
    const saved = markSaved(edited, currentId(edited), checkArgs(edited))
    expect(loaded(saved, 'p', currentLists(saved))).toBe(saved)
    const outside = loaded(saved, 'p', lists({ hooks: [e('team/h')] }))
    expect(paths(outside, 'hooks')).toEqual(['team/h'])
    expect(canUndo(outside)).toBe(false)
    expect(outside.instance).not.toBe(saved.instance)
    const kept = loaded(edited, 'p', lists({ hooks: [e('team/h')] }))
    expect(currentLists(kept)).toEqual(currentLists(edited))
    expect(kept.instance).toBe(edited.instance)
  })

  it('an outside change under unsaved edits moves the saved marker to the snapshot equal to the file, else to none', () => {
    let d = applyEdit(createDraft('p', lists()), { type: 'remove', section: 'presets', index: 0 })
    const afterFirst = currentLists(d)
    d = applyEdit(d, { type: 'remove', section: 'settings', index: 0 })
    // The file now differs from every snapshot: undoing back to the old saved snapshot is not "saved".
    const other = loaded(d, 'p', lists({ hooks: [e('team/h')] }))
    expect(other.savedId).toBeNull()
    expect(isDirty(undo(undo(other)))).toBe(true)
    // The file now equals the first edit (another window saved it): that snapshot is the clean point.
    const same = loaded(d, 'p', afterFirst)
    expect(isDirty(same)).toBe(true)
    expect(isDirty(undo(same))).toBe(false)
    // The file now equals what is shown: clean.
    expect(isDirty(loaded(d, 'p', currentLists(d)))).toBe(false)
  })

  it('a save or check sends only the lists the person changed, so the daemon leaves the others as they are (ADR-0523)', () => {
    let d = createDraft('p', lists({ hooks: [e('team/h', 'claude')] }), 7 as unknown as bigint)
    expect(checkArgs(d)).toEqual({ path: 'p' })
    d = applyEdit(d, { type: 'remove', section: 'instructions', index: 0 })
    expect(checkArgs(d)).toEqual({ path: 'p', instructions: [{ path: 'team/b.md', backend: null }] })
    expect(saveArgs(d, d.generation!)).toEqual({ path: 'p', instructions: [{ path: 'team/b.md', backend: null }], root_generation: 7 })
    d = applyEdit(d, { type: 'setTag', section: 'hooks', index: 0, backend: null })
    d = applyEdit(d, { type: 'remove', section: 'folders', index: 0 })
    expect(checkArgs(d)).toEqual({
      path: 'p',
      instructions: [{ path: 'team/b.md', backend: null }],
      hooks: [{ path: 'team/h', backend: null }],
      folders: [],
    })
    // Undone back to its first entries, a list is left out again.
    d = undo(undo(d))
    expect(checkArgs(d)).toEqual({ path: 'p', instructions: [{ path: 'team/b.md', backend: null }] })
    d = undo(d)
    expect(Object.keys(checkArgs(d))).not.toContain('instructions')
    expect(checkArgs(d)).toEqual({ path: 'p' })
  })

  // ADR-0523 d1: a list changed outside this editor (the LLM's preset.add) under unsaved edits is not one the person changed.
  it('a read that brings an outside change under unsaved edits does not make an untouched list look changed', () => {
    let d = createDraft('p', lists())
    d = applyEdit(d, { type: 'remove', section: 'skills', index: 0 })
    d = loaded(d, 'p', lists({ instructions: [e('team/a.md'), e('team/b.md'), e('team/llm.md')] }))
    expect(d.savedId).toBeNull()
    expect(checkArgs(d)).toEqual({ path: 'p', skills: [] })
    // Undone back to the start, nothing is the person's change; the outside instruction stays the file's.
    expect(checkArgs(undo(d))).toEqual({ path: 'p' })
  })

  // ADR-0523 d1: a save answer that carries a newer list the save left out does not make that list look changed for the next save.
  it('a save answer with a newer omitted list, while another edit is pending, leaves that list out of the next save', () => {
    let d = createDraft('p', lists())
    d = applyEdit(d, { type: 'remove', section: 'skills', index: 0 })
    const sentId = currentId(d)
    const sent = checkArgs(d)
    d = applyEdit(d, { type: 'remove', section: 'settings', index: 0 })
    d = markSaved(d, sentId, sent)
    d = loaded(d, 'p', lists({ skills: [], instructions: [e('team/llm.md')] }))
    expect(checkArgs(d)).toEqual({ path: 'p', settings: [] })
  })

  // A save whose snapshot an edit after an undo cut off: the sent lists are on disk, so the base takes them.
  it('a save of a snapshot no longer in the history measures the next edits from the lists it sent', () => {
    let d = createDraft('p', lists())
    d = applyEdit(d, { type: 'remove', section: 'skills', index: 0 })
    const sentId = currentId(d)
    const sent = checkArgs(d)
    d = applyEdit(undo(d), { type: 'remove', section: 'settings', index: 0 })
    d = markSaved(d, sentId, sent)
    expect(d.savedId).toBeNull()
    // The undo of the skills removal is a change against the file now, so it is sent.
    expect(checkArgs(d)).toEqual({ path: 'p', skills: [{ path: 'team/review', backend: 'codex' }], settings: [] })
  })

  it('bound replaces the generation every time (null unbinds); loaded keeps it, also when a clean draft starts afresh', () => {
    const g = (n: number) => n as unknown as bigint
    const d = bound(createDraft('p', lists()), g(3))
    expect(d.generation).toBe(3)
    expect(bound(d, g(3))).toBe(d)
    const moved = bound(d, g(4))
    expect(moved.generation).toBe(4)
    expect(saveArgs(moved, moved.generation!).root_generation).toBe(4)
    expect(bound(moved, null).generation).toBeNull()
    const edited = applyEdit(moved, { type: 'remove', section: 'presets', index: 0 })
    expect(loaded(edited, 'p', lists({ hooks: [e('team/h')] })).generation).toBe(4)
    const fresh = loaded(moved, 'p', lists({ hooks: [e('team/h')] }))
    expect(fresh.instance).not.toBe(moved.instance)
    expect(fresh.generation).toBe(4)
    expect(loaded(null, 'p', lists()).generation).toBeNull()
  })

  it('markSaved makes that snapshot the file; applyPathMap rewrites the file too', () => {
    let d = applyEdit(createDraft('p', lists()), { type: 'remove', section: 'presets', index: 0 })
    d = markSaved(d, currentId(d), checkArgs(d))
    expect(d.file).toEqual(currentLists(d))
    d = applyEdit(d, { type: 'applyPathMap', map: { 'team/a.md': 'team/z.md' } })
    expect(d.file.instructions.map(x => x.path)).toEqual(['team/z.md', 'team/b.md'])
    expect(isDirty(d)).toBe(false)
  })

  // ADR-0503 d5: the fields of a settings row ride the draft for the agent target's dim; they are no edit and never sent.
  it("a settings row keeps preset.get's field names; they are left out of the save and of the comparison with the file", () => {
    const read = {
      presets: [],
      instructions: [{ path: 'team/a.md', line: 3, fields: null }],
      skills: [],
      hooks: [],
      settings: [
        { path: 'team/s.yaml', line: 4, fields: ['claude'] },
        { path: 'team/gone.yaml', line: 5, fields: null },
      ],
      folders: [],
    }
    const got = listsOf(read)
    expect(got.settings).toStrictEqual([{ path: 'team/s.yaml', backend: null, fields: ['claude'] }, { path: 'team/gone.yaml', backend: null }])
    expect(got.instructions).toStrictEqual([{ path: 'team/a.md', backend: null }])
    expect(entryArgs(got).settings).toStrictEqual([{ path: 'team/s.yaml' }, { path: 'team/gone.yaml' }])
    const d = createDraft('team/p.yaml', got)
    const plain = { ...got, settings: [e('team/s.yaml'), e('team/gone.yaml')] }
    expect(loaded(d, 'team/p.yaml', plain)).toBe(d)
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
