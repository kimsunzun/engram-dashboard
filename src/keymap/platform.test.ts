import { afterEach, describe, expect, it, vi } from 'vitest'

import { isMacPlatform } from './platform'

describe('isMacPlatform', () => {
  afterEach(() => {
    vi.restoreAllMocks()
  })

  it('MacIntel → true; Win32 → false', () => {
    const platform = vi.spyOn(navigator, 'platform', 'get')
    platform.mockReturnValue('MacIntel')
    expect(isMacPlatform()).toBe(true)
    platform.mockReturnValue('Win32')
    expect(isMacPlatform()).toBe(false)
  })
})
