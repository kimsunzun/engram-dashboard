import { FileCode, FileQuestionMark, FileText, Folder, FolderCog, Layers, SlidersHorizontal, Webhook } from 'lucide-react'
import { describe, expect, it } from 'vitest'

import { kindIcon } from './kindIcon'

describe('kindIcon (ADR-0420)', () => {
  it('gives each kind its icon', () => {
    expect(kindIcon('Folder')).toBe(Folder)
    expect(kindIcon('Instruction')).toBe(FileText)
    expect(kindIcon('Skill')).toBe(FolderCog)
    expect(kindIcon('SkillFile')).toBe(FileText)
    expect(kindIcon('Hook')).toBe(Webhook)
    expect(kindIcon('HookFile')).toBe(FileCode)
    expect(kindIcon('Settings')).toBe(SlidersHorizontal)
    expect(kindIcon('Preset')).toBe(Layers)
  })

  it('a row with no kind (broken, behind a link) gets the unknown-file icon', () => {
    expect(kindIcon(null)).toBe(FileQuestionMark)
    expect(kindIcon(undefined)).toBe(FileQuestionMark)
  })
})
