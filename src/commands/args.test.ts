import { describe, expect, it } from 'vitest'

import { isUuid, optionalFlag, optionalText, quoteArg, requireCoords, requireText } from './args'

describe('a required text', () => {
  it('is given back as it came', () => {
    expect(requireText({ token: ' a ' }, 'token', 'x.y')).toBe(' a ')
    expect(requireCoords({ viewId: 'v', slotId: 's', more: 1 }, 'x.y')).toEqual({ viewId: 'v', slotId: 's' })
  })

  it.each([undefined, {}, { token: null }, { token: '' }, { token: 1 }])('is refused, naming the command and the argument: %j', args => {
    expect(() => requireText(args, 'token', 'x.y')).toThrow(/^\[x\.y\] token required$/)
  })

  it('coordinates name the missing one', () => {
    expect(() => requireCoords({ slotId: 's' }, 'x.y')).toThrow('[x.y] viewId required')
    expect(() => requireCoords({ viewId: 'v' }, 'x.y')).toThrow('[x.y] slotId required')
  })
})

describe('an optional argument', () => {
  it.each([undefined, {}, { a: undefined }, { a: null }])('is not given: %j', args => {
    expect(optionalText(args, 'a', 'x.y')).toBeUndefined()
    expect(optionalFlag(args, 'a', 'x.y')).toBeUndefined()
  })

  it('empty and false are given', () => {
    expect(optionalText({ a: '' }, 'a', 'x.y')).toBe('')
    expect(optionalFlag({ a: false }, 'a', 'x.y')).toBe(false)
  })

  it('of another type is refused', () => {
    expect(() => optionalText({ a: 1 }, 'a', 'x.y')).toThrow('[x.y] a must be a string')
    expect(() => optionalFlag({ a: 'true' }, 'a', 'x.y')).toThrow('[x.y] a must be a boolean')
  })
})

it('isUuid takes a UUID in either letter case and nothing around it', () => {
  const id = '0f8fad5b-d9cb-469f-a165-70867728950e'
  expect([id, id.toUpperCase()].map(isUuid)).toEqual([true, true])
  expect([`${id} `, id.slice(1), '', null, 7].map(isUuid)).toEqual([false, false, false, false, false])
})

it('quoteArg writes any value, also one JSON cannot', () => {
  const loop: Record<string, unknown> = {}
  loop.self = loop
  expect(['a', 1, null, undefined, { a: 1 }, 3n, loop].map(quoteArg)).toEqual(['"a"', '1', 'null', 'undefined', '{"a":1}', '3n', 'object'])
})
