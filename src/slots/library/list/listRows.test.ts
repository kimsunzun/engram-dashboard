import { describe, expect, it } from 'vitest'

import type { LibraryListOk } from '../../../api/busTypes'
import {
  changesExtension,
  doubleClickAction,
  filterWireKinds,
  firstFreeNumber,
  listItems,
  matchParts,
  nameOnDisk,
  NEW_ITEM_KINDS,
  newItemRow,
  numberedName,
  parentFolder,
  changeBlock,
  rowAfter,
  selectionKind,
  sortItems,
  toggledFilter,
  type ListItem,
} from './listRows'

type Row = LibraryListOk['rows'][number]

function row(path: string, kind: Row['kind'], extra: Partial<Row> = {}): Row {
  return { path, kind, name: path.split('/').pop()!, references: 0, description: '', ...extra }
}

function answer(rows: Row[], folders: string[] = []): LibraryListOk {
  return { rows, folders: folders.map(path => ({ path, name: path.split('/').pop()! })), unavailable: [] }
}

const names = (items: ListItem[]) => items.map(i => i.name)

describe('sortItems — the drawing order (PRD R12)', () => {
  const items = listItems(
    answer(
      [
        row('m/b.md', 'Instruction'),
        row('m/a.yaml', 'Preset'),
        row('m/skill', 'Skill'),
        row('m/c.yaml', 'Settings'),
        row('m/hooks', 'Hook'),
        row('m/broken.yaml', null, { state: { code: 'yaml-syntax', args: {} } }),
        row('m/d.md', 'Instruction'),
      ],
      ['m/zeta', 'm/alpha'],
    ),
    true,
  )

  it('default order: folders (skill and hook folders too) first by name, then the items by name', () => {
    expect(names(sortItems(items, null, false, false))).toEqual([
      'alpha',
      'hooks',
      'skill',
      'zeta',
      'a.yaml',
      'b.md',
      'broken.yaml',
      'c.yaml',
      'd.md',
    ])
  })

  it('name descending reverses the folders and the items, folders still first', () => {
    expect(names(sortItems(items, 'name', true, false))).toEqual([
      'zeta',
      'skill',
      'hooks',
      'alpha',
      'd.md',
      'c.yaml',
      'broken.yaml',
      'b.md',
      'a.yaml',
    ])
  })

  it('kind follows the filter order (instruction · skill · hook · settings · preset), equal kinds by name ascending, a broken row last', () => {
    const files = sortItems(items, 'kind', false, false).filter(i => !i.folderish)
    expect(names(files)).toEqual(['b.md', 'd.md', 'c.yaml', 'a.yaml', 'broken.yaml'])
  })

  it('kind descending reverses the kinds only — equal kinds stay by name ascending; folders stay first by name', () => {
    const sorted = sortItems(items, 'kind', true, false)
    expect(names(sorted)).toEqual(['alpha', 'hooks', 'skill', 'zeta', 'broken.yaml', 'a.yaml', 'c.yaml', 'b.md', 'd.md'])
  })

  it('location sorts by the parent folder, equal locations by name', () => {
    const hits = listItems(answer([row('m/z/a.md', 'Instruction'), row('m/a/b.md', 'Instruction'), row('m/a/a.md', 'Instruction')]), true)
    expect(sortItems(hits, 'location', false, false).map(i => i.path)).toEqual(['m/a/a.md', 'm/a/b.md', 'm/z/a.md'])
    expect(sortItems(hits, 'location', true, false).map(i => i.path)).toEqual(['m/z/a.md', 'm/a/a.md', 'm/a/b.md'])
  })

  it('at the top the built-in mount goes last in any order (PRD R43)', () => {
    const top = listItems(answer([], ['built-in', 'alpha', 'zeta']), true)
    expect(names(sortItems(top, null, false, true))).toEqual(['alpha', 'zeta', 'built-in'])
    expect(names(sortItems(top, 'name', true, true))).toEqual(['zeta', 'alpha', 'built-in'])
  })

  it('names compare without case and with numbers in order', () => {
    const many = listItems(answer([row('m/b10.md', 'Instruction'), row('m/B2.md', 'Instruction'), row('m/a.md', 'Instruction')]), true)
    expect(names(sortItems(many, null, false, false))).toEqual(['a.md', 'B2.md', 'b10.md'])
  })
})

describe('listItems', () => {
  it('a mount row carries its state; Show built-in off leaves the built-in mount and its items out', () => {
    const top: LibraryListOk = {
      rows: [row('built-in/presets/default.yaml', 'Preset')],
      folders: [
        { path: 'team', name: 'team', state: 'missing', state_why: 'C:/gone' },
        { path: 'built-in', name: 'built-in', state: 'ok' },
      ],
      unavailable: [],
    }
    const shown = listItems(top, true)
    expect(shown.map(i => i.path)).toEqual(['team', 'built-in', 'built-in/presets/default.yaml'])
    expect(shown[0]).toMatchObject({ kind: 'Folder', folderish: true, mountState: 'missing', mountWhy: 'C:/gone', references: null })
    expect(listItems(top, false).map(i => i.path)).toEqual(['team'])
  })
})

describe('filter', () => {
  it('a checked skill or hook also sends its file kind; nothing checked = every kind (null)', () => {
    expect(filterWireKinds([])).toBeNull()
    expect(filterWireKinds(['preset', 'skill'])).toEqual(['Skill', 'SkillFile', 'Preset'])
    expect(filterWireKinds(['hook', 'instruction', 'settings'])).toEqual(['Instruction', 'Hook', 'HookFile', 'Settings'])
  })

  it('toggling keeps the fixed order', () => {
    expect(toggledFilter(['preset'], 'instruction')).toEqual(['instruction', 'preset'])
    expect(toggledFilter(['instruction', 'preset'], 'preset')).toEqual(['instruction'])
  })
})

describe('row helpers', () => {
  const item = (kind: ListItem['kind'], extra: Partial<ListItem> = {}): ListItem => ({
    path: 'm/x',
    name: 'x',
    kind,
    folderish: kind === 'Folder' || kind === 'Skill' || kind === 'Hook',
    references: 0,
    description: '',
    problem: null,
    mountState: null,
    mountWhy: null,
    defaultState: null,
    ...extra,
  })

  it('selection kinds are the shell words; a skill file counts as its skill, a broken row as a file', () => {
    expect(['Folder', 'Instruction', 'Skill', 'SkillFile', 'Hook', 'HookFile', 'Settings', 'Preset', null].map(k => selectionKind(item(k as ListItem['kind'])))).toEqual([
      'folder',
      'instruction',
      'skill',
      'skill',
      'hook',
      'hook',
      'settings',
      'preset',
      'file',
    ])
  })

  it("a mount's top and a folder behind a link can be neither renamed nor deleted; everything else can, in the built-in too", () => {
    const blocked = (path: string, extra: Partial<ListItem> = {}) => changeBlock(item('Folder', { path, ...extra }))
    expect(blocked('team')).toBe('mount')
    expect(blocked('built-in')).toBe('builtin')
    expect(blocked('team/link', { kind: null, problem: { code: 'path-through-link', args: {} } })).toBe('link')
    expect(blocked('team/broken.yaml', { kind: null, problem: { code: 'yaml-syntax', args: {} } })).toBeNull()
    expect(blocked('built-in/presets')).toBeNull()
  })

  it.each([
    ['a.md', 'a.txt', true],
    ['a.md', 'a', true],
    ['a.b.md', 'a.b', true],
    ['a.md', 'b.md', false],
    ['a.md', 'a.MD', false],
    ['LICENSE', 'LICENSE.md', false],
  ])('a file %s renamed to %s changes or drops its extension: %s; a folder never does', (from, to, changes) => {
    expect(changesExtension(item('Instruction', { path: `m/${from}`, name: from }), to)).toBe(changes)
    expect(changesExtension(item('Folder', { path: `m/${from}`, name: from }), to)).toBe(false)
  })

  it.each([
    ['the next row', ['a', 'b', 'c', 'd'], 'b', ['a', 'b', 'c', 'd'], 'c'],
    ['the next one still shown', ['a', 'b', 'c', 'd'], 'b', ['a', 'd'], 'd'],
    ['the one before the last', ['a', 'b', 'c'], 'c', ['a', 'b'], 'b'],
    ['none', ['a'], 'a', ['a'], null],
    ['none for a row that was not there', ['a'], 'x', [], null],
  ])('after a row left: %s', (_what, before, gone, shown, next) => {
    expect(rowAfter(before, gone, shown)).toBe(next)
  })

  it('the name on disk is the last part of the path, whatever name a skill gives itself', () => {
    expect(nameOnDisk(item('Skill', { path: 'm/review-old', name: 'review' }))).toBe('review-old')
    expect(nameOnDisk(item('Folder', { path: 'm', name: 'm' }))).toBe('m')
  })

  it('a double-click enters a folder, opens a file, does nothing on a preset or a folder behind a link', () => {
    expect(doubleClickAction(item('Folder'))).toBe('enter')
    expect(doubleClickAction(item('Skill'))).toBe('enter')
    expect(doubleClickAction(item('SkillFile'))).toBe('open')
    expect(doubleClickAction(item(null, { problem: { code: 'yaml-syntax', args: {} } }))).toBe('open')
    expect(doubleClickAction(item('Preset'))).toBeNull()
    expect(doubleClickAction(item(null, { problem: { code: 'path-through-link', args: {} } }))).toBeNull()
  })

  it('on a phone a file has nothing to open it with; a folder is entered', () => {
    document.documentElement.dataset.device = 'phone'
    try {
      expect(doubleClickAction(item('SkillFile'))).toBeNull()
      expect(doubleClickAction(item('Folder'))).toBe('enter')
    } finally {
      delete document.documentElement.dataset.device
    }
  })

  it('parentFolder: a mount has none', () => {
    expect(parentFolder('team/a/b.md')).toBe('team/a')
    expect(parentFolder('team')).toBeNull()
  })

  it('matchParts marks every case-insensitive occurrence', () => {
    expect(matchParts('Abcab', 'ab')).toEqual([
      { text: 'Ab', hit: true },
      { text: 'c', hit: false },
      { text: 'ab', hit: true },
    ])
    expect(matchParts('xyz', 'q')).toEqual([{ text: 'xyz', hit: false }])
  })
})

describe('new names (PRD R17)', () => {
  it('the number goes before a file extension; a folder takes it at the end', () => {
    expect(numberedName('New markdown.md', 1, false)).toBe('New markdown.md')
    expect(numberedName('New markdown.md', 2, false)).toBe('New markdown (2).md')
    expect(numberedName('New folder', 3, true)).toBe('New folder (3)')
    expect(numberedName('v1.2', 2, true)).toBe('v1.2 (2)')
  })

  it('the first free number skips taken names regardless of case', () => {
    expect(firstFreeNumber('New folder', true, [])).toBe(1)
    expect(firstFreeNumber('New folder', true, ['new folder', 'New folder (2)'])).toBe(3)
    expect(firstFreeNumber('New preset.yaml', false, ['New preset.yaml', 'New preset (3).yaml'])).toBe(2)
  })
})

describe('newItemRow', () => {
  it('draws a made file with its kind and name, a made folder as a folder', () => {
    const markdown = NEW_ITEM_KINDS.find(k => k.id === 'markdown')!
    const folder = NEW_ITEM_KINDS.find(k => k.id === 'folder')!
    expect(newItemRow('m/sub/New markdown.md', markdown)).toMatchObject({ name: 'New markdown.md', kind: 'Instruction', folderish: false, references: 0 })
    expect(newItemRow('m/New folder', folder)).toMatchObject({ name: 'New folder', kind: 'Folder', folderish: true, references: null })
  })
})
