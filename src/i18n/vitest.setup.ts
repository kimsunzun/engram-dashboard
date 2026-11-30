// Vitest `setupFiles` entry (`vitest.config.ts`): runs before every test file, in every environment (jsdom and
//   `// @vitest-environment node`).
// ADR-0432: frontend tests run in English, the source language; a test that needs Korean sets it and restores English.
//   `setLanguage('en')` alone is a no-op at boot (the boot language is already `en`), so `<html lang="en">` is set here
//   too — a module re-imported after `vi.resetModules()` reads it and boots in English.

import { setLanguage } from './index'

setLanguage('en')
if (globalThis.document) document.documentElement.lang = 'en'
