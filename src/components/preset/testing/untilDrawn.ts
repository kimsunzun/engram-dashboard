// Test only — waits in virtual time until the preset editors on the page draw their sections. An editor's lists come once its draft
//   opened and a read started after that open answered (ADR-0525), several promise turns after the render.

/** Runs `advance` (the test's own virtual-time step) until `editors` editors draw their sections — at most 100 steps, a hang guard. */
export async function untilDrawn(advance: () => Promise<void>, editors = 1): Promise<void> {
  for (let step = 0; step < 100 && drawn() < editors; step++) await advance()
  await advance()
}

function drawn(): number {
  return [...document.querySelectorAll('[data-focus-scope="preset-editor"]')].filter(e => e.querySelector('[data-editor-section]') !== null).length
}
