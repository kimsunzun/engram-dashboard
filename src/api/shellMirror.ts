// A window's copy of a value the shell holds and announces: listen to the event first, read the value only once the registration is over.
// ★Side by side the two can miss a change★: an event sent before the registration never reaches this window, and the answer of a read sent
//   with it can be older than that event.
// ★The retry is there because the event plane can refuse right after boot★: refused once and left, the window looks right and misses every later change. It
//   covers a refusal, not silence (known residual): a `listen` that never settles keeps the read from going out.
// Which of an event and an answer is the newer one is each caller's own rule: some values carry a revision, some do not.
// The shell owns these values, not the daemon, so invoke and listen are called directly; `ShellIpc` is where a test plugs in a fake (ADR-0012).

import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { getCurrentWindow } from '@tauri-apps/api/window'

import { retryAsync, RetryCancelledError } from '../util/retryInvoke'

/** The contact point with Tauri. `listen` resolves to the registration's release. */
export interface ShellIpc {
  listen(event: string, handler: (payload: unknown) => void): Promise<() => void>
  invoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T>
}

/** For an event the shell sends to every window alike. */
export const shellIpc: ShellIpc = {
  listen: (event, handler) => listen<unknown>(event, e => handler(e.payload)),
  invoke: <T>(cmd: string, args?: Record<string, unknown>) => invoke<T>(cmd, args),
}

/**
 * For an event the shell sends to one window (`emit_to`). ★The target is needed★: `listen` defaults to `Any`, and Tauri wakes an `Any` listener
 * whatever window an event is for (`match_any_or_filter`), so this window would take another one's. The label comes from Tauri, never from the hash or settings.
 */
export const windowIpc: ShellIpc = {
  listen: (event, handler) => listen<unknown>(event, e => handler(e.payload), { target: getCurrentWindow().label }),
  invoke: shellIpc.invoke,
}

export interface ShellListen<T> {
  /** Names the caller in the log. */
  tag: string
  event: string
  listen(event: string, handler: (payload: T) => void): Promise<() => void>
  onEvent(payload: T): void
  /** What this window goes without once every try was refused — the end of the log line. */
  deaf: string
}

/**
 * Registers, trying a refusal again, then runs `next` once; `listening` = `false` when every try was refused. Returns the disposer: after it no
 * event and no `next` comes, and a registration still on its way is released as it arrives.
 */
// ADR-0102
export function listenThen<T>(
  { tag, event, listen, onEvent, deaf }: ShellListen<T>,
  next: (listening: boolean, isCancelled: () => boolean) => unknown,
): () => void {
  let disposed = false
  let release: (() => void) | undefined
  const isCancelled = () => disposed

  void (async () => {
    let listening = false
    try {
      const off = await retryAsync(
        () =>
          listen(event, payload => {
            // An event can still come between the registration and its release.
            if (!disposed) onEvent(payload)
          }),
        { isCancelled, onRetry: (err, attempt) => console.warn(`[${tag}] ${event} subscription retry #${attempt}:`, err) },
      )
      if (disposed) {
        off()
        return
      }
      release = off
      listening = true
    } catch (e) {
      if (e instanceof RetryCancelledError) return
      console.error(`[${tag}] ${event} subscription failed — ${deaf}:`, e)
    }
    if (!disposed) next(listening, isCancelled)
  })()

  return () => {
    disposed = true
    release?.()
    release = undefined
  }
}

export interface ShellRead<T> {
  tag: string
  /** The shell command read, for the log. */
  cmd: string
  read(): Promise<T>
  onAnswer(answer: T): void
  /** What stays as it was once every try failed — the end of the log line. */
  unread: string
  onUnread?(): void
  isCancelled(): boolean
}

/** Reads the value, trying a failure again; nothing is called once cancelled. */
// ADR-0102
export async function readRetried<T>({ tag, cmd, read, onAnswer, unread, onUnread, isCancelled }: ShellRead<T>): Promise<void> {
  try {
    const answer = await retryAsync(read, {
      isCancelled,
      onRetry: (err, attempt) => console.warn(`[${tag}] ${cmd} retry #${attempt}:`, err),
    })
    if (!isCancelled()) onAnswer(answer)
  } catch (e) {
    if (e instanceof RetryCancelledError) return
    console.error(`[${tag}] ${cmd} failed — ${unread}:`, e)
    onUnread?.()
  }
}
