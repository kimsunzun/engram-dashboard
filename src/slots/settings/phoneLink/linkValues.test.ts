// What the shell of a phone reads of a typed name, server and address (`linkValues.ts`).

import { afterEach, describe, expect, it, vi } from 'vitest'

import { isServerUrl, isSocketAddress, MAX_NAME_CHARS, phonePcNameError } from './linkValues'

const SERVERS = ['https://relay.example.com', 'http://192.168.0.10:3340', 'https://münchen.example/']
const NO_SERVERS = ['relay', 'relay.example.com', 'https://', '//relay.example.com', 'https://a b']
const ADDRESSES = ['192.168.0.7:47120', '0.0.0.0:0', '255.255.255.255:65535', '[::1]:47120', '[fe80::1%3]:1', '[::ffff:10.0.0.1]:80']
const NO_ADDRESSES = ['nowhere', '192.168.0.7', '192.168.0.256:1', '192.168.00.7:1', '192.168.0.7:65536', '192.168.0:1', 'desk:47120', '::1:47120', '[::1]', '[12345::]:1', '192.168.0.7:1 ']

describe('linkValues', () => {
  it.each(SERVERS)('%s is a server address', text => {
    expect(isServerUrl(text)).toBe(true)
  })
  it.each(NO_SERVERS)('%s is none', text => {
    expect(isServerUrl(text)).toBe(false)
  })

  it.each(ADDRESSES)('%s is an IP address and port', text => {
    expect(isSocketAddress(text)).toBe(true)
  })
  it.each(NO_ADDRESSES)('%s is none', text => {
    expect(isSocketAddress(text)).toBe(false)
  })

  describe('in a WebView without `URL.canParse`', () => {
    afterEach(() => {
      vi.restoreAllMocks()
    })
    it('reads the same', () => {
      vi.spyOn(URL, 'canParse').mockImplementation(() => {
        throw new TypeError('URL.canParse is not a function')
      })
      expect([...SERVERS, ...NO_SERVERS].filter(isServerUrl)).toEqual(SERVERS)
      expect([...ADDRESSES, ...NO_ADDRESSES].filter(isSocketAddress)).toEqual(ADDRESSES)
    })
  })

  const at = (code: number) => String.fromCodePoint(code)
  // Rust: `trim`, 1 to 64 `chars()`, no `char::is_control`.
  it.each([
    ['nothing typed', '', null],
    ['a space, an @ and an invisible character', `my desk @ home${at(0x200b)}`, null],
    ['64 characters, one outside the BMP', 'n'.repeat(MAX_NAME_CHARS - 1) + at(0x1f600), null],
    ['U+0085 at an end, which the shell trims', `desk${at(0x85)}`, null],
    ['64 characters and a U+0085 at an end', 'n'.repeat(MAX_NAME_CHARS) + at(0x85), null],
    ['one too many', 'n'.repeat(MAX_NAME_CHARS + 1), 'phone.nameTooLong'],
    ['a tab', `a${at(9)}b`, 'phone.nameCharacters'],
    ['a line break', `a${at(10)}b`, 'phone.nameCharacters'],
    ['U+007F', `a${at(0x7f)}`, 'phone.nameCharacters'],
    ['U+0085 between', `a${at(0x85)}b`, 'phone.nameCharacters'],
    ['U+0085 alone: nothing is left of it', at(0x85), 'phone.nameCharacters'],
  ])('a name: %s', (_name, name, error) => {
    expect(phonePcNameError(name)).toBe(error)
  })
})
