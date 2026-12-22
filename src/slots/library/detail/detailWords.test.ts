import { describe, expect, it } from 'vitest'

import { BusCommandError } from '../../../api/agentClient'
import { failureWhy, formatSize, reasonCode } from './detailWords'

describe('detailWords — refusal clauses and sizes of the detail pane', () => {
  it("reads the reason code from a daemon refusal's args and from a shell local-OS refusal", () => {
    const daemon = new BusCommandError({ code: 'INVALID_ARGUMENT', message: 'm', args: { code: 'path-alias', args: {} } })
    expect(reasonCode(daemon)).toBe('path-alias')
    expect(reasonCode(new BusCommandError({ code: 'INTERNAL', message: 'm' }))).toBe('INTERNAL')
    expect(reasonCode({ code: 'outside-mount', args: {} })).toBe('outside-mount')
    expect(reasonCode(new Error('socket closed'))).toBeNull()
  })

  it('words the four refusals the first detail screen owes, and names any other code', () => {
    expect(failureWhy({ code: 'outside-skill-folder', args: {} })).toBe('the file is not inside its skill folder')
    expect(failureWhy({ code: 'outside-mount', args: {} })).toBe('the file lies outside its library folder')
    expect(failureWhy({ code: 'path-alias', args: {} })).toBe('its name on disk differs from the one asked for (a short name)')
    expect(failureWhy({ code: 'cursor-invalid', args: {} })).toBe('the file list changed while it was read — select the skill again')
    expect(failureWhy({ code: 'io-timeout', args: {} })).toBe('refused (io-timeout)')
    expect(failureWhy(new Error('socket closed'))).toBe('socket closed')
  })

  it('formats sizes in bytes, KB and MB', () => {
    expect(formatSize(512)).toBe('512 bytes')
    expect(formatSize(1536)).toBe('1.5 KB')
    expect(formatSize(5 * 1024 * 1024)).toBe('5 MB')
  })
})
