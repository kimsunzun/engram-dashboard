// The zoom steps in percent, smallest first: the choices of the setting `zoom.default` and what the ends of the zoom are. The shell decides by its own
//   list (`src-tauri/src/layout/zoom.rs`); `zoomSteps.test.ts` holds the two together.
// ADR-0596

export const ZOOM_STEPS = [25, 33, 50, 67, 75, 80, 90, 100, 110, 125, 150, 175, 200, 250, 300, 400, 500] as const

export const SMALLEST_ZOOM = Math.min(...ZOOM_STEPS)
export const LARGEST_ZOOM = Math.max(...ZOOM_STEPS)
