// ADR-0548: how a settings control sends its value — no [Save]: a switch goes when pressed, a field on Enter or when left — also one sent before that did
//   not land. One sender per control;
//   a control may hold several fields that go together (a connection method and its address). `useSettingSend` binds one to a component.
// ★One send in flight★: a newer value waits and goes when the answer comes; what it replaced before being sent is dropped.
// ★What a control shows★ = its own value while that is typed, on its way or not accepted, else the last one the daemon confirmed, else the
//   daemon's state. So a pushed state or a late read never replaces a value being typed or sent.
// ★A state that came while a send was out is newer than its answer★: the submitted value is not put over it.
// ★A send can see that it is no longer wanted★ (`superseded`) and give up before anything goes out ([`NOT_SENT`]) — for one that first waits for
//   something else.
// ★A refusal or no answer★: a typed value stays; any other value (a switch) goes back to the daemon's state. `problem` keeps what came of it, for a control
//   that says something about it itself; the rest the run says (`daemonWait.tsx`). After no answer the state is read again first. A value found there, or that
//   the state came to hold while the send was out, has landed: the run is no failure. A value the daemon's state comes to hold later is not refused any more.
// ★A control that is off holds nothing of its own★ (`Host.off`): what was typed or refused goes, a send that comes back refused leaves nothing, and a leave
//   sends nothing — a value out of sight must not go out later.
// DOM-free: the component's part is `Host`.

import { refusalOf, type Refusal } from '../../components/ui/daemonWait'
import { isNoAnswer } from '../../lib/refusalCode'

export type SettingValue = boolean | string | null
export type SettingFields = Record<string, SettingValue>

/** Why the last send of `fields` did not land, kept as data for its reader to word at render (ADR-0373). */
export interface SettingProblem {
  fields: string[]
  /** Absent = no answer in time: it may have landed; or a typed value it was about has been replaced or sent again. */
  refusal?: Refusal
}

/** What a send resolves with when it sent nothing. */
export const NOT_SENT = Symbol('not sent')

export interface Host<F extends SettingFields> {
  /** The daemon's values as the screen shows them; `null` = not known — then nothing typed is sent. */
  saved: F | null
  /** The fields a person types; the others go back to the daemon's state when a send fails. */
  typed: readonly (keyof F & string)[]
  /** A value as the daemon words it — what is sent and compared (a blank URL = `default`). */
  word(field: string, value: SettingValue): SettingValue
  /** The value is one the screen itself refuses: it stays typed and is never sent. */
  refuses(field: string, value: SettingValue): boolean
  /** Unavailable now: it shows what the daemon has (head). Its host calls [`SettingSender.drop`] as this turns on. */
  off: boolean
  /**
   * Sends the worded values; rejects when they did not land. Resolves with the values as they landed when the answer says them, else with
   * nothing. `superseded()` = a newer value of one of these fields waits.
   */
  send(patch: Partial<F>, superseded: () => boolean): Promise<Partial<F> | typeof NOT_SENT | void>
  /** Reads the daemon's values again; `null` = could not. Absent = there is nothing to read. */
  reread?(): Promise<F | null>
  /** Runs `action` in the control's lock group (`DaemonWait.run`) — called in the same turn as the press, so a leave sees the run. */
  run(action: () => Promise<void>): Promise<unknown>
}

type Own = { value: SettingValue; state: 'typed' | 'sent' | 'refused' }

export class SettingSender<F extends SettingFields> {
  /** What came of the last send that did not land, for each of its fields until a newer value of it. */
  problem: SettingProblem | null = null
  private readonly own = new Map<string, Own>()
  private readonly confirmed = new Map<string, SettingValue>()
  /** The values last sent of the fields `problem` is about. */
  private asked: SettingFields = {}
  private inFlight: SettingFields | null = null
  /** The daemon's values as this send went out, and its fields the state has held as sent since. */
  private atSend: { saved: F | null; seen: Set<string> } = { saved: null, seen: new Set() }
  private next: SettingFields | null = null
  private draining: Promise<void> | null = null
  /** Ends the read after no answer: a newer value came, and does not wait for it. */
  private stopReading: (() => void) | null = null

  constructor(
    private readonly host: () => Host<F>,
    private readonly changed: () => void,
  ) {}

  /** The value on screen; `undefined` while the daemon's state is not known. */
  shown<K extends keyof F & string>(field: K): F[K] | undefined {
    const own = this.own.get(field)
    return (own !== undefined ? own.value : this.known(field)) as F[K] | undefined
  }

  /** The person typed `value`; the next `commit` sends it. */
  type(field: keyof F & string, value: string): void {
    this.own.set(field, { value, state: 'typed' })
    this.replaced([field])
    this.changed()
  }

  /**
   * Sends what was typed since the last commit — with `again`, a refused or unanswered value too: what a person's Enter or leaving of the field means
   * (`SentField`). Without it for a leave of the panel, which asks about such a value instead — but for the field it takes the focus from first
   * (`confirmLeave`): that one is left.
   */
  commit(again = false): void {
    this.admit(this.take(again ? ['typed', 'refused'] : ['typed']))
  }

  /** Sends `values` together, at once — nothing when they are what the daemon has or is being sent. */
  set(values: Partial<F>): void {
    const patch = values as SettingFields
    const fields = Object.keys(patch)
    if (fields.every(field => this.same(field, patch[field], this.going(field)))) {
      for (const field of fields) if (!this.isGoing(field)) this.own.delete(field)
      this.changed()
    } else this.admit(patch)
  }

  /** A send is open. */
  sending(): boolean {
    return this.draining !== null
  }

  /** Until no send is open. */
  async idle(): Promise<void> {
    while (this.draining !== null) await this.draining
  }

  /** The value on screen is the daemon's. */
  landed(field: keyof F & string): boolean {
    const own = this.own.get(field)
    return own === undefined || (own.state !== 'sent' && this.same(field, own.value, this.known(field)))
  }

  /** The problem no longer holds, for a reason only the caller knows. */
  dismissProblem(): void {
    if (this.problem === null) return
    this.problem = null
    this.changed()
  }

  /** Back to the daemon's values, but for what is on its way; its problem goes too. */
  drop(): void {
    let changed = this.problem !== null
    this.problem = null
    for (const [field, own] of this.own) {
      if (own.state === 'sent') continue
      this.own.delete(field)
      changed = true
    }
    if (changed) this.changed()
  }

  /** A typed value the daemon does not have — a leave drops it. */
  pending(): boolean {
    return [...this.own].some(([field, own]) => own.state !== 'sent' && !this.same(field, own.value, this.known(field)))
  }

  /** The daemon's state came anew: it stands in for what was confirmed, and ends a problem it settles. */
  savedChanged(): void {
    const { saved, typed } = this.host()
    if (saved === null) return
    let ended = this.confirmed.size > 0
    this.confirmed.clear()
    for (const field of Object.keys(this.inFlight ?? {})) if (this.same(field, this.inFlight![field], saved[field])) this.atSend.seen.add(field)
    for (const field of typed) {
      const own = this.own.get(field)
      if (own?.state !== 'refused' || !this.same(field, own.value, saved[field])) continue
      this.own.delete(field)
      ended = true
    }
    // ADR-0548: over once the state holds all that was asked — not with a method's value alone while its switch is still off.
    const problem = this.problem
    if (problem !== null && problem.fields.every(field => this.same(field, this.asked[field], saved[field]))) {
      this.problem = null
      ended = true
    }
    if (ended) this.changed()
  }

  private known(field: string): SettingValue | undefined {
    return this.confirmed.has(field) ? this.confirmed.get(field) : this.host().saved?.[field]
  }

  private isGoing(field: string): boolean {
    return (this.next !== null && field in this.next) || (this.inFlight !== null && field in this.inFlight)
  }

  /** What the daemon will have once everything on its way has landed. */
  private going(field: string): SettingValue | undefined {
    if (this.next !== null && field in this.next) return this.next[field]
    if (this.inFlight !== null && field in this.inFlight) return this.inFlight[field]
    return this.known(field)
  }

  private same(field: string, a: SettingValue, b: SettingValue | undefined): boolean {
    return b !== undefined && this.host().word(field, a) === this.host().word(field, b)
  }

  /** The typed fields in one of `states` that have to be sent; one that is what the daemon has ends here. */
  private take(states: readonly Own['state'][]): SettingFields {
    const patch: SettingFields = {}
    const host = this.host()
    if (host.saved === null || host.off) return patch
    for (const field of host.typed) {
      const own = this.own.get(field)
      if (own === undefined || !states.includes(own.state) || host.refuses(field, own.value)) continue
      if (!this.same(field, own.value, this.going(field))) patch[field] = own.value
      else if (this.isGoing(field)) this.own.set(field, { value: own.value, state: 'sent' })
      else this.own.delete(field)
    }
    return patch
  }

  /** The fields of `problem` other than `fields` that the daemon still does not have as they were sent. */
  private stillLost(fields: readonly string[]): string[] {
    return (this.problem?.fields ?? []).filter(field => !fields.includes(field) && !this.same(field, this.asked[field], this.known(field)))
  }

  /** A newer value of `fields` came, typed or to be sent: `problem` is over for them. */
  // ADR-0548 decision 3: not for an on or off that did not land, which holds the link switch also once its value is corrected or sent alone.
  private replaced(fields: readonly string[]): void {
    if (!this.problem?.fields.some(field => fields.includes(field))) return
    const lost = this.stillLost(fields)
    if (lost.length === 0) {
      this.problem = null
      return
    }
    // The same object: a person may have accepted it (`PcConnectionTab`).
    this.problem.fields = lost
    if (fields.some(field => this.host().typed.includes(field))) delete this.problem.refusal
  }

  private admit(patch: SettingFields): void {
    const fields = Object.keys(patch)
    if (fields.length > 0) {
      for (const field of fields) this.own.set(field, { value: patch[field], state: 'sent' })
      this.replaced(fields)
      this.next = { ...this.next, ...patch }
      this.stopReading?.()
      if (this.draining === null) this.draining = this.drain()
    }
    this.changed()
  }

  private async drain(): Promise<void> {
    // Again when a value came between the last answer and the end of the run.
    do await this.host().run(() => this.sendAll())
    while (this.next !== null)
    this.draining = null
    this.changed()
  }

  /**
   * Rejects with the last rejection that still counts, so the run settles as that: one for a value that a later send took the place of does not, one that
   * left a value of its own behind does, whatever landed after it.
   */
  private async sendAll(): Promise<void> {
    let failure: { error: unknown; fields: string[] } | null = null
    while (this.next !== null) {
      const patch: SettingFields = this.next
      this.next = null
      if (failure !== null && failure.fields.every(field => field in patch)) failure = null
      this.inFlight = patch
      this.atSend = { saved: this.host().saved, seen: new Set() }
      const sent = await this.sendOne(patch)
      this.inFlight = null
      if (sent === NOT_SENT) this.notSent(patch)
      else {
        const landed = this.settled(patch, sent)
        const next: SettingFields | null = this.next
        const fields = Object.keys(patch).filter(field => !(next !== null && field in next) && !this.same(field, patch[field], this.known(field)))
        if ('error' in sent && !landed && (next === null || fields.length > 0)) failure = { error: sent.error, fields }
      }
      this.changed()
    }
    if (failure !== null) throw failure.error
  }

  private async sendOne(patch: SettingFields): Promise<{ landed: SettingFields } | { error: unknown } | typeof NOT_SENT> {
    const fields = Object.keys(patch)
    const host = this.host()
    try {
      const superseded = () => this.next !== null && fields.some(field => field in this.next!)
      const landed = await host.send(Object.fromEntries(fields.map(field => [field, host.word(field, patch[field])])) as Partial<F>, superseded)
      return landed === NOT_SENT ? NOT_SENT : { landed: { ...patch, ...(landed as SettingFields | undefined) } }
    } catch (error) {
      if (!isNoAnswer(error) || host.reread === undefined || this.next !== null) return { error }
      const now = await Promise.race([host.reread(), new Promise<null>(resolve => (this.stopReading = () => resolve(null)))])
      this.stopReading = null
      return now !== null && fields.every(field => this.same(field, patch[field], now[field])) ? { landed: patch } : { error }
    }
  }

  /** Nothing went out: what a newer value does not replace goes with it, or is back to not sent when there is none. */
  private notSent(patch: SettingFields): void {
    if (this.next !== null) {
      this.next = { ...patch, ...this.next }
      return
    }
    for (const field of Object.keys(patch)) {
      const own = this.own.get(field)
      if (own?.state !== 'sent') continue
      if (this.host().typed.includes(field) && !this.host().off) this.own.set(field, { value: own.value, state: 'typed' })
      else this.own.delete(field)
    }
  }

  /** Takes what came of a send; whether the daemon has the values, which a rejected send can also have. */
  private settled(patch: SettingFields, sent: { landed: SettingFields } | { error: unknown }): boolean {
    if ('landed' in sent) {
      const { saved, seen } = this.atSend
      for (const [field, value] of Object.entries(sent.landed)) {
        // The state changed since, or has held this value already: it is the newer one.
        const now = this.host().saved?.[field]
        if (!seen.has(field) && (now === undefined || saved === null || this.same(field, now, saved[field]))) this.confirmed.set(field, value)
      }
    }
    // Not a field with a newer value: one waiting to be sent, or typed since.
    const about = Object.keys(patch).filter(
      field => this.own.get(field)?.state === 'sent' && (this.next === null || !(field in this.next)),
    )
    if ('landed' in sent) {
      for (const field of about) this.own.delete(field)
      return true
    }
    const { typed, off } = this.host()
    if (off) {
      for (const field of about) this.own.delete(field)
      return false
    }
    // The state came to hold it while the send was out. By `known`: after a newer answer the state may still be the one from before it.
    const held = about.length > 0 && about.every(field => !typed.includes(field) && this.same(field, patch[field], this.known(field)))
    for (const field of about) {
      if (typed.includes(field)) this.own.set(field, { value: patch[field], state: 'refused' })
      else this.own.delete(field)
    }
    if (about.length === 0 || held) return held
    // A typed value says so itself (`own`).
    const fields = [...this.stillLost(about).filter(field => !typed.includes(field)), ...about]
    this.asked = { ...this.asked, ...patch }
    this.problem = isNoAnswer(sent.error) ? { fields } : { fields, refusal: refusalOf(sent.error) }
    return false
  }
}
