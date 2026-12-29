// jsdom lays nothing out: that the hidden texts still take their height is the browser's (`visibility`); here, that all stand in one cell and one shows.
import { cleanup, render, screen } from '@testing-library/react'
import { afterEach, expect, it } from 'vitest'

import { OneCellText } from './OneCellText'

afterEach(cleanup)

const TEXTS = { help: 'Connects PCs on other networks.', stale: 'This may be out of date.', none: '' }
const view = (shown: keyof typeof TEXTS) => <OneCellText texts={TEXTS} shown={shown} id="line" testId="line" />

it('keeps every text in the same cell and shows one of them', () => {
  const { container, rerender } = render(view('help'))
  for (const shown of ['help', 'stale', 'none'] as const) {
    rerender(view(shown))
    const texts = [...(container.firstElementChild as HTMLElement).children] as HTMLElement[]
    expect(texts.map(el => el.textContent)).toEqual(Object.values(TEXTS))
    expect(new Set(texts.map(el => el.style.gridArea)).size).toBe(1)
    expect(texts[0].style.gridArea).toMatch(/^1 \/ 1/)
    expect(texts.every(el => el.style.display !== 'none')).toBe(true)
    expect(texts.filter(el => el.style.visibility !== 'hidden').map(el => el.textContent)).toEqual([TEXTS[shown]])
  }
  expect((container.firstElementChild as HTMLElement).classList).toContain('grid')
})

it('gives the id and the test id to the visible text alone, so it describes a control', () => {
  const { rerender } = render(view('help'))
  expect(screen.getByTestId('line').textContent).toBe(TEXTS.help)
  rerender(view('stale'))
  expect(screen.getByTestId('line').textContent).toBe(TEXTS.stale)
  expect(document.querySelectorAll('#line')).toHaveLength(1)
  expect(document.getElementById('line')).toBe(screen.getByTestId('line'))
})
