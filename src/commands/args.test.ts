import { describe, expect, it } from 'vitest'

import { canonicalUuid, isUuid, optionalFlag, optionalText, quoteArg, requireCoords, requireText } from './args'
import { CommandFailure } from './registry'

const ID = '0f8fad5b-d9cb-469f-a165-70867728950e'
const OTHER = '7c9e6679-7425-40de-944b-e07fc1f90ae7'

describe('a required text', () => {
  it('is given back as it came', () => {
    expect(requireText({ token: ' a ' }, 'token', 'x.y')).toBe(' a ')
  })

  it.each([undefined, {}, { token: null }, { token: '' }, { token: 1 }])('is refused, naming the command and the argument: %j', args => {
    expect(() => requireText(args, 'token', 'x.y')).toThrow(/^\[x\.y\] token required$/)
  })

})

describe('the coordinates of a slot', () => {
  it('name the missing one', () => {
    expect(() => requireCoords({ slotId: ID }, 'x.y')).toThrow('[x.y] viewId required')
    expect(() => requireCoords({ viewId: ID }, 'x.y')).toThrow('[x.y] slotId required')
  })

  // T-395: the layout's own spelling, which the page compares as text. The shell takes each of these.
  it.each([ID, ID.toUpperCase(), ` ${ID} `, ID.replace(/-/g, ''), `{${ID.toUpperCase()}}`, `urn:uuid:${ID}`])('come back as the layout spells them: %j', given => {
    expect(requireCoords({ viewId: given, slotId: OTHER, more: 1 }, 'x.y')).toEqual({ viewId: ID, slotId: OTHER })
    expect(requireCoords({ viewId: OTHER, slotId: given }, 'x.y')).toEqual({ viewId: OTHER, slotId: ID })
  })

  it.each(['1', 'main', ' ', ID.slice(1), `{${ID}`, `{${ID.replace(/-/g, '')}}`, `${ID}-1`, ID.replace('-', '')])('that are no UUID are refused, naming which: %j', given => {
    expect(canonicalUuid(given)).toBeNull()
    for (const [key, args] of [['viewId', { viewId: given, slotId: ID }], ['slotId', { viewId: ID, slotId: given }]] as const) {
      const failure = (() => {
        try {
          return requireCoords(args, 'x.y')
        } catch (e) {
          return e
        }
      })()
      expect(failure).toBeInstanceOf(CommandFailure)
      expect(failure).toMatchObject({ code: 'INVALID_ARGUMENT', message: `[x.y] ${key} must be a UUID (got: ${JSON.stringify(given)})` })
    }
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
  expect([ID, ID.toUpperCase()].map(isUuid)).toEqual([true, true])
  expect([`${ID} `, ID.slice(1), '', null, 7].map(isUuid)).toEqual([false, false, false, false, false])
})

it('quoteArg writes any value, also one JSON cannot', () => {
  const loop: Record<string, unknown> = {}
  loop.self = loop
  expect(['a', 1, null, undefined, { a: 1 }, 3n, loop].map(quoteArg)).toEqual(['"a"', '1', 'null', 'undefined', '{"a":1}', '3n', 'object'])
})
