// Minimum window size computation of TRD S26-window-chrome §7-7 — left margin + 12 before the first tab + active tab 45 + `+` box 32 + empty draggable area 42 + settings button 28 + number badge + buttons 3 × 46 ·
//   height = title row 40 + area minimum 30.

import { describe, expect, it } from 'vitest'

import { minWindowSize } from './metrics'

describe('minWindowSize', () => {
  it('under a finger the row above the content keeps its place too: 48 px more', () => {
    expect(minWindowSize({ leadingInset: 0, markerW: null, buttons: false, coarse: true, settingsWindow: false }).height).toBe(70 + 48)
  })

  it.each([
    ['one digit (text width + 8 on each side is narrower than the minimum 28)', 23, 325],
    ['two digits', 30.5, 328],
    ['three digits', 37, 334],
  ])('number marker %s — marker width %s → width %s · height 70', (_name, markerW, width) => {
    expect(minWindowSize({ leadingInset: 0, markerW, buttons: true, coarse: false, settingsWindow: false })).toEqual({ width, height: 70 })
  })

  it('an unmeasured marker (0 width) also counts as the minimum 28', () => {
    expect(minWindowSize({ leadingInset: 0, markerW: 0, buttons: true, coarse: false, settingsWindow: false }).width).toBe(325)
  })

  it('waiting mode (no settings · marker · button) = 131 · if the OS draws the buttons the button share is subtracted · the left margin is added', () => {
    expect(minWindowSize({ leadingInset: 0, markerW: null, buttons: false, coarse: false, settingsWindow: false })).toEqual({ width: 131, height: 70 })
    expect(minWindowSize({ leadingInset: 0, markerW: 28, buttons: false, coarse: false, settingsWindow: false }).width).toBe(187)
    expect(minWindowSize({ leadingInset: 80, markerW: 28, buttons: true, coarse: false, settingsWindow: false }).width).toBe(405)
  })

  // ADR-0587
  it('a settings window: 580 x 480, or the title row where that is wider', () => {
    const settings = { markerW: 28, buttons: true, coarse: false, settingsWindow: true }
    expect(minWindowSize({ leadingInset: 0, ...settings })).toEqual({ width: 580, height: 480 })
    expect(minWindowSize({ leadingInset: 400, ...settings })).toEqual({ width: 725, height: 480 })
  })
})
