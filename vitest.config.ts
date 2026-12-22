// vitest config — frontend logic unit tests (testing-strategy HIGH gap #1).
// Colocation convention: tests are *.test.ts / *.test.tsx next to the source. The environment is jsdom (clientFactory uses
// window/localStorage, daemonClient uses globalThis.WebSocket/crypto).
// Separate from vite.config.ts (the app build config) — zero effect on the build pipeline (tsc && vite build).
// *.test.tsx added: render-branch tests of React components such as ViewLayoutRenderer (@testing-library/react).
import { fileURLToPath, URL } from 'node:url'

import react from '@vitejs/plugin-react'
import { defineConfig } from 'vitest/config'

export default defineConfig({
  plugins: [react()],
  // ADR-0047: the same `@/*` alias applied to tests too (paired with vite.config.ts — it is a separate config so redeclared).
  resolve: {
    alias: {
      '@': fileURLToPath(new URL('./src', import.meta.url)),
    },
  },
  test: {
    environment: 'jsdom',
    // The stub is turned off only for the files whose raw text a test reads (?raw): index.css (the regression gate index.css.test.ts),
    // libraryList.css (its focus-look selectors, LibraryListPane.test.tsx), editorRow.css (its selection fills, PresetEditor.test.tsx ·
    // AgentTargetEditor.test.tsx) and fileLines.css (the detail file list's fills, LibraryDetailPane.test.tsx) — the default
    // (css: false) replaces CSS imports with an empty string and such a test passes silently (measured). The rest of the CSS (chat.css
    // etc.) is stubbed as is.
    css: { include: [/index\.css/, /libraryList\.css/, /editorRow\.css/, /fileLines\.css/] },
    include: ['src/**/*.test.ts', 'src/**/*.test.tsx'],
    // ADR-0432: every test file starts in English (the source language); a test that needs Korean sets it.
    // The other one forgets, after each test, that a modal of that test just closed.
    setupFiles: ['./src/i18n/vitest.setup.ts', './src/components/ui/vitest.setup.ts'],
    globals: false,
  },
})
