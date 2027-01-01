// What the shell of a phone reads of a typed server and address (`linkValues.ts`).

import { describe, expect, it } from 'vitest'

import { isServerUrl, isSocketAddress } from './linkValues'

describe('linkValues', () => {
  it.each(['https://relay.example.com', 'http://192.168.0.10:3340', 'https://münchen.example/'])('%s is a server address', text => {
    expect(isServerUrl(text)).toBe(true)
  })
  it.each(['relay', 'relay.example.com', 'https://', '//relay.example.com', 'https://a b'])('%s is none', text => {
    expect(isServerUrl(text)).toBe(false)
  })

  it.each(['192.168.0.7:47120', '0.0.0.0:0', '255.255.255.255:65535', '[::1]:47120', '[fe80::1%3]:1', '[::ffff:10.0.0.1]:80'])('%s is an IP address and port', text => {
    expect(isSocketAddress(text)).toBe(true)
  })
  it.each(['nowhere', '192.168.0.7', '192.168.0.256:1', '192.168.00.7:1', '192.168.0.7:65536', '192.168.0:1', 'desk:47120', '::1:47120', '[::1]', '[12345::]:1', '192.168.0.7:1 '])('%s is none', text => {
    expect(isSocketAddress(text)).toBe(false)
  })
})
