import { describe, expect, it } from 'vitest'

import { splitFrontMatter } from './frontMatter'

describe('splitFrontMatter — the library rule for the front-matter box (PRD SD33)', () => {
  it('splits the YAML between the fences from the body after the closing fence', () => {
    expect(splitFrontMatter('---\nname: a\ndescription: b\n---\n# Title\n')).toEqual({
      yaml: 'name: a\ndescription: b\n',
      body: '# Title\n',
    })
  })

  it('takes CRLF line ends and fences with spaces around them', () => {
    expect(splitFrontMatter('--- \r\nname: a\r\n  ---\r\nbody')).toEqual({ yaml: 'name: a\r\n', body: 'body' })
  })

  it('has none without an opening fence on the first line, without a closing fence, or with nothing between', () => {
    expect(splitFrontMatter('# Title\n---\nname: a\n---\n')).toBeNull()
    expect(splitFrontMatter('---\nname: a\n')).toBeNull()
    expect(splitFrontMatter('---\n---\nbody')).toBeNull()
  })

  it('keeps a block of only whitespace, as the daemon does', () => {
    expect(splitFrontMatter('---\n  \n---\nbody')).toEqual({ yaml: '  \n', body: 'body' })
  })

  it('a leading BOM hides the fence, as in the daemon', () => {
    expect(splitFrontMatter('\uFEFF---\nname: a\n---\nbody')).toBeNull()
  })
})
