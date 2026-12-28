import { describe, expect, it } from 'vitest'

import { saveOutcomeText } from './presetWords'

describe('saveOutcomeText', () => {
  it('a save refused because the file changed during it says to save again, not the reason code (T-249)', () => {
    const outcome = {
      outcome: 'refused',
      code: 'CONFLICT',
      message: 'rev-mismatch',
      args: { code: 'rev-mismatch', args: { path: 'team/p.yaml', rev: 'r2' } },
    } as const
    expect(saveOutcomeText(outcome)).toBe('the file changed during the save — save again')
  })
})
