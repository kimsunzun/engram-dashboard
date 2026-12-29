// The daemon's answers of a delete and a rename that removed the references to a lone SKILL.md or hooks.json (`removed_references`, asset-library
//   crate `ops/reference_fix.rs`; its test: `an_answer_that_detached_a_lone_marker_names_exactly_the_lines_the_file_lost`), taken by a view of
//   another preset: what it shows, its baseline and every undo step hold the lines the file has.
// ADR-0339 · ADR-0525 decision 3

import { beforeEach, describe, expect, it, vi } from 'vitest'

import type { LibraryDeleteOk, LibraryRenameOk } from '../../api/busTypes'

vi.mock('../../api/clientFactory', () => ({ agentClient: { busCommand: vi.fn() } }))

import { installFakeDraftShell, removeFakeDraftShell } from '../../api/testing/fakeDraftShell'
import { deleteReplyMap, followReply, moveReplyMap } from './draftReplies'
import { applyEdit, applyMap, emptyView, entryArgs, isDirty, shownLists, takeEntry, undo, type DraftLists, type ViewDraft } from './presetDraft'

const P = 'm/p.yaml'
const nothing = { skipped: [], agents: [], stopped: null, new_agent_preset: null }

function deleted(path: string, folder: string): LibraryDeleteOk {
  return {
    ...nothing,
    items: [{ path, status: 'done', trashed: { mount: 'm', bundle: 'b', path: path.slice(2) }, code: null, args: null }],
    detached: [path],
    detached_exact: [folder],
    written: [P],
  }
}

function renamed(path: string, folder: string): LibraryRenameOk {
  const to = `${folder}/other.txt`
  return {
    ...nothing,
    items: [{ path, status: 'done', to, trashed: [], original: null, left: [], code: null, args: null }],
    mapping: [{ from: path, to, exact: false }],
    detached: [path],
    detached_exact: [folder],
    written: [P],
    trees: [],
  }
}

describe('the drafts after a lone marker file went with its references', () => {
  let drafts: ReturnType<typeof installFakeDraftShell>
  beforeEach(() => {
    drafts = installFakeDraftShell()
    return removeFakeDraftShell
  })

  describe.each([
    ['skills', 'm/review/SKILL.md'],
    ['hooks', 'm/review/hooks.json'],
  ] as const)('%s', (section, path) => {
    it.each([
      ['a delete', () => deleteReplyMap(deleted(path, 'm/review'))],
      ['a rename', () => moveReplyMap(renamed(path, 'm/review'))],
    ])('%s: the folder and the file go, the other files of the folder stay, in what is shown, the baseline and the undo steps', async (_what, rows) => {
      const e = (at: string) => ({ path: at, backend: null })
      const lists: DraftLists = { presets: [], instructions: [e('m/review/ref.md'), e(path)], skills: [], hooks: [], settings: [], folders: [], [section]: [e('m/review'), e('m/kept')] }
      const wire = entryArgs(lists)
      drafts.put('d', P, wire)
      const loaded = takeEntry(emptyView(P), {
        daemon_id: 'd', path: P, rev: 1, current: wire, baseline: wire, base_rev: 'r1', dirty: false, saving: false, baseline_unknown: false,
      })
      const edited = applyEdit(loaded, { type: 'add', section: 'instructions', entries: [e('m/new.md')] })
      drafts.entry('d', P)!.current = entryArgs(shownLists(edited)!)

      const map = rows()
      expect(await followReply('d', () => map)).toBeNull()
      const after = applyMap(edited, { mapping: map.mapping, removed: map.removed, removed_exact: map.removedExact, moved: [] })

      const paths = (l: Record<string, unknown>, of: string) => (l[of] as { path: string }[]).map(entry => entry.path)
      const shown = (view: ViewDraft) => entryArgs(shownLists(view)!)
      expect(paths(shown(after), 'instructions')).toEqual(['m/review/ref.md', 'm/new.md'])
      expect(paths(shown(after), section)).toEqual(['m/kept'])
      const { current, baseline } = drafts.entry('d', P)!
      expect(current).toEqual(shown(after))
      expect(shown(undo(after))).toEqual(baseline)
      expect(isDirty(undo({ ...after, baseline }))).toBe(false)
    })
  })
})
