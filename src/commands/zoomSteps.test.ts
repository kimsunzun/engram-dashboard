// ADR-0596: the page's zoom steps are the shell's.

import { expect, it } from 'vitest'

import zoomSource from '../../src-tauri/src/layout/zoom.rs?raw'
import { LARGEST_ZOOM, SMALLEST_ZOOM, ZOOM_STEPS } from './zoomSteps'

it("the page's zoom steps are the shell's", () => {
  const shell = /^\s*steps!\[([^\]]*)\]/m.exec(zoomSource)?.[1].match(/\d+/g)?.map(Number)
  expect(ZOOM_STEPS).toEqual(shell)
  expect([SMALLEST_ZOOM, LARGEST_ZOOM]).toEqual([25, 500])
})
