import { describe, expect, it } from 'vitest'

import { buildTree, inMount, renamedPath, sameIds, withExpanded, type LibraryFolderRow, type MountStatusRow, type TreeRow } from './treeModel'

function mount(name: string, extra: Partial<MountStatusRow> = {}): MountStatusRow {
  return { name, path: `C:/lib/${name}`, default: false, builtin: false, writable: true, state: 'ok', ...extra }
}
const builtin = mount('built-in', { builtin: true, writable: false })

function folder(path: string, extra: Partial<LibraryFolderRow> = {}): LibraryFolderRow {
  return { path, name: path.slice(path.lastIndexOf('/') + 1), skill: false, hook: false, ...extra }
}

const ids = (rows: TreeRow[] | null): string[] => (rows ?? []).map(r => r.id)

describe('buildTree — the tree rows from library.status and library.folders', () => {
  it('puts the user mounts in status order and the built-in last, even when the daemon lists it first (PRD R43)', () => {
    expect(ids(buildTree([builtin, mount('team'), mount('mine')], [], true))).toEqual(['team', 'mine', 'built-in'])
  })

  it('leaves the built-in out when this number hides it', () => {
    expect(ids(buildTree([mount('team'), builtin], [], false))).toEqual(['team'])
  })

  it('nests folders by path under their mount, sorted by name, and a mount without folders is a leaf', () => {
    const rows = buildTree(
      [mount('team'), mount('empty')],
      [folder('team/skills/b', { skill: true }), folder('team/rules'), folder('team/skills'), folder('team/skills/A', { hook: true })],
      true,
    )
    const team = rows[0]
    expect(ids(team.children)).toEqual(['team/rules', 'team/skills'])
    const skills = team.children![1]
    expect(ids(skills.children)).toEqual(['team/skills/A', 'team/skills/b'])
    expect(skills.children!.map(r => [r.skill, r.hook])).toEqual([
      [false, true],
      [true, false],
    ])
    expect(rows[1].children).toBeNull()
  })

  it("takes a mount's row from library.status, not its own row in library.folders", () => {
    const rows = buildTree([mount('team', { state: 'missing', state_why: 'gone' })], [folder('team', { state: 'ok' })], true)
    expect(rows).toHaveLength(1)
    expect(rows[0].mount?.state).toBe('missing')
    expect(rows[0].children).toBeNull()
  })

  it('drops a folder whose mount is not in the status answer yet', () => {
    expect(buildTree([mount('team')], [folder('other/x')], true)[0].children).toBeNull()
  })
})

describe('withExpanded', () => {
  it('adds or removes one id and keeps the others in order', () => {
    expect(withExpanded(['a', 'b'], 'c', true)).toEqual(['a', 'b', 'c'])
    expect(withExpanded(['a', 'b', 'c'], 'b', false)).toEqual(['a', 'c'])
  })

  it('answers the same array when nothing changes', () => {
    const set = ['a']
    expect(withExpanded(set, 'a', true)).toBe(set)
    expect(withExpanded(set, 'b', false)).toBe(set)
  })
})

describe('inMount and renamedPath — following a renamed mount', () => {
  it('a path is in a mount when it is the mount or below it, names compared without case', () => {
    expect(inMount('team', 'team')).toBe(true)
    expect(inMount('Team/rules', 'team')).toBe(true)
    expect(inMount('teams/rules', 'team')).toBe(false)
  })

  it('moves a path under the new name and leaves others alone', () => {
    expect(renamedPath('team/rules/a', 'team', 'crew')).toBe('crew/rules/a')
    expect(renamedPath('team', 'team', 'crew')).toBe('crew')
    expect(renamedPath('teams/x', 'team', 'crew')).toBeNull()
  })
})

describe('sameIds', () => {
  it('compares two id lists as sets', () => {
    expect(sameIds(['a', 'b'], ['b', 'a'])).toBe(true)
    expect(sameIds(['a'], ['a', 'b'])).toBe(false)
    expect(sameIds(['a', 'c'], ['a', 'b'])).toBe(false)
  })
})
