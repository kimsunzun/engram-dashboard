// Vitest `setupFiles` entry (`vitest.config.ts`): after each test the window forgets that a modal just closed (`modalStack.ts`
//   `followsModal`) — a test's cleanup closes its dialogs, and the next test's dialog would come up held as if it followed them.
//   Registered before a file's own `afterEach` hooks, so it runs after them (Vitest runs them in reverse order).

import { afterEach } from 'vitest'

import { resetModalCloseForTest } from './modalStack'

afterEach(resetModalCloseForTest)
