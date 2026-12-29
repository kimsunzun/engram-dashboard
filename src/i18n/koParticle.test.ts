// ADR-0509: the Korean particle helper against the case table shared with the daemon's `ko::particle`, its rule over randomly
//   sampled Hangul syllables (fast-check; the Rust test walks the whole range), the attached-particle rewrite, and the list of
//   `ko.ts` keys where the rewrite fires.

// hangul-ok-begin
import fc from 'fast-check'
import { afterEach, describe, expect, it } from 'vitest'

import casesText from '../../crates/engram-dashboard-base/src/ko_particle_cases.tsv?raw'
import { __test__, setLanguage, t } from './index'
import { ko } from './ko'
import { ATTACHED_PARTICLE, CLOSING_MARKS, applyParticles, particle, type Particle } from './koParticle'

const PAIRS: Particle[] = ['object', 'subject', 'topic', 'direction']

const cases = casesText
  .split('\n')
  .map(line => line.replace(/\r$/, ''))
  .filter(line => line !== '' && !line.startsWith('#'))
  .map(line => line.split('\t'))

describe('particle', () => {
  it('every case of the shared table picks its four forms', () => {
    expect(cases.length).toBeGreaterThanOrEqual(30)
    for (const [value, ...forms] of cases) {
      expect(forms, JSON.stringify(value)).toHaveLength(4)
      expect(PAIRS.map(p => particle(value, p)), JSON.stringify(value)).toEqual(forms)
    }
  })

  it('a Hangul syllable picks by its final consonant whatever comes before it and whatever closing marks follow it', () => {
    const syllable = fc.integer({ min: 0xac00, max: 0xd7a3 })
    const marks = fc.array(fc.constantFrom(...Array.from(CLOSING_MARKS)), { maxLength: 3 }).map(a => a.join(''))
    fc.assert(
      fc.property(fc.string(), syllable, marks, (before, code, after) => {
        const jong = (code - 0xac00) % 28
        const value = before + String.fromCodePoint(code) + after
        expect(particle(value, 'object')).toBe(jong === 0 ? '를' : '을')
        expect(particle(value, 'subject')).toBe(jong === 0 ? '가' : '이')
        expect(particle(value, 'topic')).toBe(jong === 0 ? '는' : '은')
        expect(particle(value, 'direction')).toBe(jong === 0 || jong === 8 ? '로' : '으로')
      }),
    )
  })

  it('a value ending in a Latin letter takes the pair form', () => {
    fc.assert(
      fc.property(fc.string(), fc.constantFrom(...'abcxyzABCXYZ'), (before, last) => {
        expect(PAIRS.map(p => particle(before + last, p))).toEqual(['을(를)', '이(가)', '은(는)', '(으)로'])
      }),
    )
  })
})

describe('applyParticles', () => {
  it('rewrites a particle attached to a value (closing marks between) and followed by a space, punctuation or the end', () => {
    const values = { a: '본점', b: '회사' }
    expect(applyParticles('「{a}」로 표시', values, 'ko')).toBe('「{a}」으로 표시')
    expect(applyParticles('{b}을 지울까요?', values, 'ko')).toBe('{b}를 지울까요?')
    expect(applyParticles('{a}는', values, 'ko')).toBe('{a}은')
    expect(applyParticles('{b}이, {a}가.', values, 'ko')).toBe('{b}가, {a}이.')
  })

  it('reads a pair form as written and picks again from the real value', () => {
    expect(applyParticles('「{a}」(으)로 표시', { a: '서울' }, 'ko')).toBe('「{a}」로 표시')
    expect(applyParticles('「{a}」을(를) 제거', { a: '회사' }, 'ko')).toBe('「{a}」를 제거')
  })

  it('leaves alone a particle-like syllable that starts a word, a detached particle, a token without a value, and English', () => {
    const values = { a: '본점' }
    expect(applyParticles('{a}이다', values, 'ko')).toBe('{a}이다')
    expect(applyParticles('{a}로그', values, 'ko')).toBe('{a}로그')
    expect(applyParticles('{a} 를', values, 'ko')).toBe('{a} 를')
    expect(applyParticles('{b}를 ', values, 'ko')).toBe('{b}를 ')
  })

  it('rewrites a pair form whole or leaves it alone, never only its first syllable', () => {
    const values = { a: '회사' }
    expect(applyParticles('{a}을(를) 지우기', values, 'ko')).toBe('{a}를 지우기')
    expect(applyParticles('{a}을(를)지우기', values, 'ko')).toBe('{a}을(를)지우기')
    expect(applyParticles('{a}(으)로지우기', values, 'ko')).toBe('{a}(으)로지우기')
    expect(applyParticles('{a}은(는)', values, 'ko')).toBe('{a}는')
    expect(applyParticles('「{a}」로 표시', values, 'en')).toBe('「{a}」로 표시')
  })

  it('reads the token with the same grammar as WORD_PLACEHOLDER (FIX A)', () => {
    expect(ATTACHED_PARTICLE.source.startsWith(__test__.WORD_PLACEHOLDER.source)).toBe(true)
    expect(ATTACHED_PARTICLE.global).toBe(true)
  })

  // A new site is reviewed here: a Korean value with a particle right after a token joins this list only on purpose.
  it('fires in exactly these ko keys', () => {
    const fired: string[] = []
    for (const [ns, group] of Object.entries(ko as unknown as Record<string, Record<string, string>>)) {
      for (const [key, value] of Object.entries(group)) {
        if ([...value.matchAll(ATTACHED_PARTICLE)].length === 0) continue
        fired.push(`${ns}.${key}`)
        // The rewrite really acts there: a value with a final consonant and one without give different text.
        const all = (v: string) => Object.fromEntries([...value.matchAll(__test__.WORD_PLACEHOLDER)].map(m => [m[1], v]))
        expect(applyParticles(value, all('본점'), 'ko'), `${ns}.${key}`).not.toBe(applyParticles(value, all('회사'), 'ko'))
      }
    }
    expect(fired.sort()).toEqual([
      'agentPresetsEdit.whyMountUnavailable',
      'graphLinks.agentFailed',
      'graphLinks.graphFailed',
      'graphLinks.revealFailed',
      'launch.agentHarnessUnavailable',
      'launch.builtinUnavailable',
      'launch.codexSameNameSkills',
      'launch.harnessTagNotAllowed',
      'launch.libraryUnavailableSkipped',
      'launch.libraryUnavailableSkippedItems',
      'launch.skillNameInvalid',
      'libraryList.createFailed',
      'libraryList.deleteFailed',
      'libraryList.deleteTitle',
      'libraryList.nameInvalid',
      'libraryList.newAgentPresetResets',
      'libraryList.notSearched',
      'libraryList.openFailed',
      'libraryList.restoreDefaultFailed',
      'libraryList.shippedBack',
      'libraryList.withoutHook',
      'libraryList.withoutSkill',
      'libraryMount.notFound',
      'libraryMount.planAlready',
      'libraryMount.planTitle',
      'libraryMount.removeTitle',
      'libraryMount.unusable',
      'pcLink.nameHint',
      'presetDrafts.openFailed',
      'presetDrafts.stillSavingTitle',
      'presetEditorB.revealFailed',
      'settings.defaultZoomLine',
      'touch.moveUnderTitle',
    ])
  })
})

describe('t() in Korean', () => {
  afterEach(() => {
    setLanguage('en')
  })

  it.each([
    ['본점', '으로', '을'],
    ['회사', '로', '를'],
    ['서울', '로', '을'],
    ['DESKTOP-1', '로', '을'],
    ['office', '(으)로', '을(를)'],
  ])('a name %s', (name, direction, object) => {
    setLanguage('ko')
    expect(t('pcLink.nameHint', { name })).toBe(`다른 PC에 「${name}」${direction} 표시됩니다`)
    expect(t('libraryMount.removeTitle', { name })).toBe(`「${name}」${object} 라이브러리에서 제거할까요?`)
    expect(t('libraryMount.planTitle', { from: 'team', to: name })).toBe(`「team」의 이름을 「${name}」${direction} 바꿀까요?`)
    expect(t('launch.harnessTagNotAllowed', { harness: name })).toBe(`여기에는 하네스 태그 ${name}${object} 쓸 수 없음`)
  })

  it('a value given as a {word} token for a later fill takes the pair form, which the fill picks again', () => {
    setLanguage('ko')
    const text = t('pcLink.nameHint', { name: '{name}' })
    expect(text).toBe('다른 PC에 「{name}」(으)로 표시됩니다')
    expect(applyParticles(text, { name: '회사' }, 'ko')).toBe('다른 PC에 「{name}」로 표시됩니다')
  })
})
// hangul-ok-end
