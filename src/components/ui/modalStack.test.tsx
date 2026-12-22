// modalStack — only the topmost modal makes the rest of the window inert, including the modals beneath it; closing it gives the
// lower modal back its turn; a body child added while a modal is open is made inert, a modal's own overlay never; whether any
// modal is open is published (ADR-0503 d3).

import { act, cleanup, render } from '@testing-library/react'
import { useRef } from 'react'
import { createPortal } from 'react-dom'
import { afterEach, describe, expect, it } from 'vitest'

import { useModalLayer, useModalOpen } from './modalStack'

function Layer({ id }: { id: string }) {
  const ref = useRef<HTMLDivElement>(null)
  useModalLayer(ref)
  return createPortal(<div ref={ref} data-layer={id} />, document.body)
}

function OpenProbe() {
  return <p data-testid="open">{String(useModalOpen())}</p>
}

const layer = (id: string) => document.querySelector(`[data-layer="${id}"]`) as HTMLElement
const inert = (el: Element) => el.hasAttribute('inert')

afterEach(() => {
  cleanup()
})

describe('modal stack', () => {
  it('two stacked modals: only the top is interactive; closing it gives the lower one back its turn', () => {
    const app = render(<p>app</p>).container
    const lower = render(<Layer id="a" />)
    expect(inert(app)).toBe(true)
    expect(inert(layer('a'))).toBe(false)
    const upper = render(<Layer id="b" />)
    expect(inert(app)).toBe(true)
    expect(inert(layer('a'))).toBe(true)
    expect(inert(layer('b'))).toBe(false)
    upper.unmount()
    expect(inert(layer('a'))).toBe(false)
    expect(inert(app)).toBe(true)
    lower.unmount()
    expect(inert(app)).toBe(false)
  })

  it('a stray child added while open is made inert and freed at close; a node inert before stays inert', async () => {
    const before = document.createElement('div')
    before.setAttribute('inert', '')
    document.body.appendChild(before)
    const open = render(<Layer id="a" />)
    const later = document.createElement('div')
    document.body.appendChild(later)
    await act(async () => {})
    expect(inert(later)).toBe(true)
    open.unmount()
    expect(inert(later)).toBe(false)
    expect(inert(before)).toBe(true)
    later.remove()
    before.remove()
  })

  it('whether a modal is open follows the stack: open while any modal is, closed after the last one closes', () => {
    const probe = render(<OpenProbe />)
    const open = () => probe.getByTestId('open').textContent
    expect(open()).toBe('false')
    const lower = render(<Layer id="a" />)
    expect(open()).toBe('true')
    const upper = render(<Layer id="b" />)
    upper.unmount()
    expect(open()).toBe('true')
    lower.unmount()
    expect(open()).toBe('false')
  })

  it("a modal mounted while another is open is not taken for a stray child — it ends on top, interactive", async () => {
    render(<Layer id="a" />)
    render(<Layer id="b" />)
    await act(async () => {})
    expect(inert(layer('b'))).toBe(false)
    expect(inert(layer('a'))).toBe(true)
  })
})
