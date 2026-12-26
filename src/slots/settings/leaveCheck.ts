// ADR-0512: the in-page leave seam — the settings panels' pending-edits registry and `confirmLeave`, which a person's leave of slots
//   from inside the page awaits before it runs (`runAsHuman` for the commands that declare `leaves`, the tab strip's ✕, the choice in `AgentMonitoringPicker`). A panel that
//   can hold edits registers under its slot id for its whole mount; the leave reads the registration of each slot it would remove.
// ★One registration per slot id, per window★ (module state — each window is its own webview). A registration is removed only by the
//   unregister its own `register` call returned, and only while it is still the entry: a remount's registration survives the old
//   mount's cleanup, whatever order React runs them in. The map keeps registration order — the order a leave reads the panels in.
// ★Only a person's in-page leave asks★: every other path (agent and bus commands, the OS close, tray, Quit, a tab drag, a reload)
//   removes a panel without asking, and its drafts go with it.
// ★The prompt is `LeavePrompt`★ (one per window, mounted by `WindowLayout`), which draws the leave being asked here and ends it.

import type { RunResult } from '../../components/ui/daemonWait'
import { SLOT_FRAME_SELECTOR } from '../../keymap/areas'

export type { RunResult } from '../../components/ui/daemonWait'

/** A card's drafted fields and values, in `peers.setNetwork` field names. */
export type CardPatch = Record<string, unknown>

/** What a panel's `save` came to — never a rejection. */
export type SaveResult = RunResult

export interface Registration {
  /** A card field holds a draft — exactly the fields `patch()` returns. */
  hasPendingEdits(): boolean
  /** The card's drafts as fields and values. */
  patch(): CardPatch
  /** The results of every waiting-piece run open in the panel now. */
  inFlight(): Promise<RunResult>[]
  /**
   * Sends the fields of `patch` that still hold a draft, with the values in `patch`; resolves `{ outcome: 'ok' }` without sending when
   * none does. Resolves, never rejects.
   */
  save(patch: CardPatch): Promise<SaveResult>
}

/** A slot a leave asks about: its registration as the leave read it, and the runs open in it then, in admission order. */
export interface LeaveEntry {
  slotId: string
  reg: Registration
  runs: Promise<RunResult>[]
}

/** The leave being asked now. */
export interface AskedLeave {
  /** Tells one asked leave from the next. */
  id: number
  /** The listed slots that hold a registration, in registration order. */
  entries: readonly LeaveEntry[]
  /** The text field the leave took the focus from ([`blurField`]) — the prompt gives it back; `null` = none. */
  field: HTMLElement | null
  /** Ends the leave — `true` runs the action. Only the first call counts. */
  settle(leave: boolean): void
}

const registrations = new Map<string, Registration>()
let asked: AskedLeave | null = null
let blocked = false
let lastId = 0
const listeners = new Set<() => void>()

function changed(): void {
  for (const listener of [...listeners]) listener()
}

/** Registers `reg` for `slotId` (replacing any entry there); the returned function removes it only while it is still the entry. */
export function register(slotId: string, reg: Registration): () => void {
  // Deleted first, so a replacing entry takes its place in registration order at the end.
  registrations.delete(slotId)
  registrations.set(slotId, reg)
  changed()
  return () => {
    if (registrations.get(slotId) === reg) {
      registrations.delete(slotId)
      changed()
    }
  }
}

/** The registration of `slotId`, if a mounted panel holds one. */
export function registrationOf(slotId: string): Registration | undefined {
  return registrations.get(slotId)
}

/** Calls `listener` when a registration comes, goes or is replaced, and when the asked leave changes. */
export function subscribeLeave(listener: () => void): () => void {
  listeners.add(listener)
  return () => {
    listeners.delete(listener)
  }
}

/** The leave being asked now — `null` when none. */
export function askedLeave(): AskedLeave | null {
  return asked
}

/**
 * Until the returned function is called every `confirmLeave` answers `false`: a person's close of this window is being asked about
 * elsewhere (the preset draft questions, `components/preset/draftClose.ts`), and one close runs at a time. One holder at a time.
 */
export function blockLeaves(): () => void {
  blocked = true
  return () => {
    blocked = false
  }
}

/**
 * Blurs the text field that has the focus inside a panel being left, and returns it: a field that sends its edit on blur (the PC tab's
 * Name) sends it now. A click on a leave control has blurred it already; a key has not. The caller owes the field its focus back.
 */
function blurField(listed: ReadonlySet<string>): HTMLElement | null {
  const field = document.activeElement
  if (!(field instanceof HTMLInputElement || field instanceof HTMLTextAreaElement)) return null
  const slotId = field.closest(SLOT_FRAME_SELECTOR)?.getAttribute('data-slot-id')
  if (!slotId || !listed.has(slotId) || !registrations.has(slotId)) return null
  field.blur()
  return field
}

/**
 * Whether a person's leave of `slots` may run: at once `true` when none of them holds a registration with a run open or a pending edit;
 * otherwise the leave is asked (`LeavePrompt`) and this resolves with its answer. ★Resolves, never rejects★ — Cancel is `false`, so a
 * caller that reports rejections (`fireAndForget`) reports nothing for it. One leave is asked at a time: another one while it is open
 * resolves `false` (logged), whatever its slots hold — and so does every leave while [`blockLeaves`] holds.
 */
export function confirmLeave(slots: readonly string[]): Promise<boolean> {
  // Before the clean check: while a prompt is open no other leave runs, not even of a clean slot.
  if (asked !== null || blocked) {
    console.warn('[leaveCheck] confirmLeave: a leave or close is already being asked — this one does not run')
    return Promise.resolve(false)
  }
  const listed = new Set(slots)
  const field = blurField(listed)
  // The runs are read here, in the call the leave control made — a run admitted before it (a Name sent by the blur above, or by the blur
  //   onto that control) is waited for.
  const entries = [...registrations]
    .filter(([slotId]) => listed.has(slotId))
    .map(([slotId, reg]) => ({ slotId, reg, runs: reg.inFlight() }))
  if (entries.every(entry => entry.runs.length === 0 && !entry.reg.hasPendingEdits())) {
    // The panel may stay after all (the command is cancelled or refused, or shows its content elsewhere), and with no prompt nothing else
    //   gives the focus back.
    field?.focus({ preventScroll: true })
    return Promise.resolve(true)
  }
  return new Promise(resolve => {
    const leave: AskedLeave = {
      id: ++lastId,
      entries,
      field,
      settle: go => {
        if (asked !== leave) return
        asked = null
        changed()
        resolve(go)
      },
    }
    asked = leave
    changed()
  })
}
