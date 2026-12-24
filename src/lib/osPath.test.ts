// displayOsPath — a Windows path shows with "\" only; everything else is left as it is.

import { describe, expect, it } from 'vitest'

import { displayOsPath } from './osPath'

describe('displayOsPath', () => {
  it.each([
    ['C:/Users/me/work', 'C:\\Users\\me\\work'],
    ['I:\\x\\qa/tmp', 'I:\\x\\qa\\tmp'],
    ['d:/', 'd:\\'],
    ['//server/share/dir', '\\\\server\\share\\dir'],
    ['\\\\server\\share/dir', '\\\\server\\share\\dir'],
  ])('a Windows path %s shows as %s', (path, shown) => {
    expect(displayOsPath(path)).toBe(shown)
  })

  it.each([
    ['a POSIX path', '/home/me/work'],
    ['a library virtual path', 'team/skills/alpha'],
    ['a relative path', 'docs/x'],
    ['a name with a colon later on', 'notes:a/b'],
    ['an empty string', ''],
  ])('%s is unchanged', (_, path) => {
    expect(displayOsPath(path)).toBe(path)
  })
})
