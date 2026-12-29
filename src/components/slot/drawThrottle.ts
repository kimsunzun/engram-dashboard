// Paces the drawings of a view whose drawing is expensive: after each one it stays quiet for `QUIET_MS`, then draws all that came meanwhile in one step (pure TS, React-independent).
//
// The caller's side: `changed()` for every change, `defer()` for one that the next is about to overtake, `flush()` before anything that must not be drawn apart from what waits,
//   `drawn()` from the commit of a publish, `drop()` when what waits is no longer wanted and on teardown (it also clears the timer).

/** The documented example value of the throttle in the AI SDK's `useChat` (https://ai-sdk.dev/docs/ai-sdk-ui/chatbot): up to 20 drawings a second still read as streaming. */
export const QUIET_MS = 50

export class DrawThrottle {
  /** Something changed since the last publish. */
  private waiting = false
  /** Published, but its commit has not come yet. */
  private undrawn = false
  // A timer, not `requestAnimationFrame`: that stands still in a minimized window.
  private timer: ReturnType<typeof setTimeout> | null = null
  private quietUntil = 0

  constructor(private readonly publish: () => void) {}

  /** Publishes at once when no wait is open; else the change waits for its end. */
  changed(): void {
    this.waiting = true
    // The clock is asked too: browsers slow the timers of a hidden page down (Chromium: once a second).
    if (this.timer === null || performance.now() >= this.quietUntil) this.flush()
  }

  /** The change waits for the end of a quiet time, and opens one when none is open. */
  defer(): void {
    this.waiting = true
    if (this.timer === null) this.openWait()
  }

  /** Publishes what waits now; does nothing when nothing waits. */
  flush(): void {
    if (!this.waiting) return
    this.waiting = false
    this.undrawn = true
    this.openWait() // Counted from here until the commit comes, so a publish that causes none does not block for ever.
    this.publish()
  }

  /** The last publish was committed: the wait counts from now, so the page has all of it free however long the drawing took. */
  drawn(): void {
    if (!this.undrawn) return
    this.undrawn = false
    this.openWait()
  }

  drop(): void {
    this.waiting = false
    this.undrawn = false
    this.closeWait()
  }

  private openWait(): void {
    this.closeWait()
    this.quietUntil = performance.now() + QUIET_MS
    this.timer = setTimeout(() => {
      this.timer = null
      this.flush()
    }, QUIET_MS)
  }

  private closeWait(): void {
    if (this.timer !== null) clearTimeout(this.timer)
    this.timer = null
  }
}
