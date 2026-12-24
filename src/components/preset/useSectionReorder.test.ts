import { describe, expect, it } from 'vitest'

import { REORDER_SECTIONS, stepTarget } from './useSectionReorder'

describe('stepTarget — one keyboard step inside a list', () => {
  it('moves one place up or down', () => {
    expect(stepTarget(1, -1, 3)).toBe(0)
    expect(stepTarget(1, 1, 3)).toBe(2)
  })

  it('gives null at the ends instead of a place outside the list', () => {
    expect(stepTarget(0, -1, 3)).toBeNull()
    expect(stepTarget(2, 1, 3)).toBeNull()
    expect(stepTarget(0, 1, 1)).toBeNull()
  })
})

describe('REORDER_SECTIONS', () => {
  it('orders presets, instructions, hooks, settings and folders, but not skills (listed by name)', () => {
    expect([...REORDER_SECTIONS].sort()).toEqual(['folders', 'hooks', 'instructions', 'presets', 'settings'])
  })
})
