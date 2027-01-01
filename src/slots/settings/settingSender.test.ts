// SettingSender (ADR-0548) — the send rules of a settings control, over a fake daemon: one send in flight with the newest value after it, what the
// control shows, Enter then blur, a refusal, no answer and the read after it, a method with its value, and what a leave reads (pending).

import { describe, expect, it, vi } from 'vitest'

import { BusCommandError, CommandDeadlineError } from '../../api/agentClient'
import { NOT_SENT, SettingSender, type Host, type SettingValue } from './settingSender'

type Fields = { on: SettingValue; url: SettingValue }

const refused = () => new BusCommandError({ code: 'INVALID_ARGUMENT', message: 'not a URL' })
const noAnswer = () => new CommandDeadlineError('peer.setNetwork', 10_000)
const settle = async () => {
  for (let i = 0; i < 20; i++) await Promise.resolve()
}

/** A control over a daemon whose answers the test gives one by one. */
function control(over: Partial<Host<Fields>> = {}) {
  const daemon = { saved: { on: false, url: '' } as Fields | null, off: false }
  const sends: Partial<Fields>[] = []
  const answers: { ok: () => Promise<void>; fail: (e: unknown) => Promise<void> }[] = []
  const runs: Promise<unknown>[] = []
  const host: Host<Fields> = {
    get saved() {
      return daemon.saved
    },
    typed: ['url'],
    word: (_field, value) => (typeof value !== 'string' ? value : value.trim() === '' ? 'default' : value.trim()),
    refuses: () => false,
    get off() {
      return daemon.off
    },
    send: patch => {
      sends.push(patch)
      return new Promise<void>((resolve, reject) => {
        answers.push({ ok: () => (resolve(), settle()), fail: e => (reject(e), settle()) })
      })
    },
    run: action => {
      const run = action().then(
        () => 'ok',
        () => 'failed',
      )
      runs.push(run)
      return run
    },
    ...over,
  }
  const changed = vi.fn()
  const sender = new SettingSender<Fields>(() => host, changed)
  /** The daemon's state comes anew. */
  const push = (saved: Fields | null) => {
    daemon.saved = saved
    sender.savedChanged()
  }
  return { sender, sends, answers, runs, push, daemon }
}

describe('what is sent', () => {
  it('a switch goes at once; a value pressed meanwhile waits, only the newest goes', async () => {
    const { sender, sends, answers } = control()
    sender.set({ on: true })
    expect(sends).toEqual([{ on: true }])
    sender.set({ on: false })
    sender.set({ on: true })
    sender.set({ on: false })
    expect(sends).toHaveLength(1)
    await answers[0].ok()
    expect(sends).toEqual([{ on: true }, { on: false }])
    await answers[1].ok()
    expect(sends).toHaveLength(2)
  })

  it('typed text goes on commit, once: again during the send it sends nothing more, and after a refusal only with `again`', async () => {
    const { sender, sends, answers } = control()
    sender.type('url', ' https://a ')
    expect(sends).toEqual([])
    sender.commit()
    sender.commit()
    expect(sends).toEqual([{ url: 'https://a' }])
    sender.commit(true)
    expect(sends).toHaveLength(1)
    await answers[0].fail(refused())
    sender.commit()
    expect(sends).toHaveLength(1)
    sender.commit(true)
    expect(sends).toEqual([{ url: 'https://a' }, { url: 'https://a' }])
  })

  it('typed text that is what the daemon has is not sent, and the daemon\'s value shows again', () => {
    const { sender, sends } = control()
    sender.type('url', 'default')
    sender.commit()
    expect(sends).toEqual([])
    expect(sender.shown('url')).toBe('')
  })

  it('the old value typed back while the new one is on its way still goes after it', async () => {
    const { sender, sends, answers } = control()
    sender.type('url', 'https://a')
    sender.commit()
    sender.type('url', '')
    sender.commit()
    await answers[0].ok()
    expect(sends).toEqual([{ url: 'https://a' }, { url: 'default' }])
  })

  it('back to the old value right after the new one landed, before the state shows it, is sent', async () => {
    const { sender, sends, answers } = control()
    sender.set({ on: true })
    await answers[0].ok()
    sender.set({ on: false })
    expect(sends).toEqual([{ on: true }, { on: false }])
  })

  it('a method and its value go in one patch, also when the value is what the daemon has', () => {
    const { sender, sends } = control()
    sender.set({ on: true, url: '' })
    expect(sends).toEqual([{ on: true, url: 'default' }])
  })

  it('a value the screen refuses is never sent and stays', () => {
    const { sender, sends } = control({ refuses: (_f, value) => value === 'bad' })
    sender.type('url', 'bad')
    sender.commit()
    expect(sends).toEqual([])
    expect(sender.shown('url')).toBe('bad')
    expect(sender.pending()).toBe(true)
  })

  it('a value that comes between the last answer and the end of the run is sent too', async () => {
    const { sender, sends, answers } = control({
      run: async action => {
        await action()
        if (sends.length === 1) sender.set({ on: false })
      },
    })
    sender.set({ on: true })
    await answers[0].ok()
    expect(sends).toEqual([{ on: true }, { on: false }])
  })
})

describe('what it shows', () => {
  it('a pushed state replaces neither a value being typed nor one being sent', async () => {
    const { sender, answers, push } = control()
    sender.type('url', 'https://mine')
    push({ on: false, url: 'https://other' })
    expect(sender.shown('url')).toBe('https://mine')
    sender.commit()
    push({ on: false, url: 'https://third' })
    expect(sender.shown('url')).toBe('https://mine')
    await answers[0].fail(refused())
    expect(sender.shown('url')).toBe('https://mine')
  })

  it('a value that landed shows until the state comes, then the state does', async () => {
    const { sender, answers, push } = control()
    sender.set({ on: true })
    await answers[0].ok()
    expect(sender.shown('on')).toBe(true)
    push({ on: false, url: '' })
    expect(sender.shown('on')).toBe(false)
  })

  it('nothing is known without a state', () => {
    const { sender, daemon } = control()
    daemon.saved = null
    expect(sender.shown('on')).toBeUndefined()
  })
})

describe('a send that does not land', () => {
  it('refused: a typed value stays with the problem until it is typed in again; a switch goes back, and its problem stays', async () => {
    const { sender, answers } = control()
    sender.set({ on: true, url: 'nope' })
    await answers[0].fail(refused())
    expect(sender.shown('on')).toBe(false)
    expect(sender.shown('url')).toBe('nope')
    expect(sender.problem).toMatchObject({ fields: ['on', 'url'], refusal: { code: 'INVALID_ARGUMENT', detail: 'not a URL' } })
    expect(sender.pending()).toBe(true)
    sender.type('url', 'nope2')
    expect(sender.problem).toEqual({ fields: ['on'] })
  })

  it('no answer: the state is read again first — found there it has landed, no problem', async () => {
    const reread = vi.fn(async () => ({ on: true, url: '' }))
    const { sender, answers, runs } = control({ reread })
    sender.set({ on: true })
    await answers[0].fail(noAnswer())
    expect(reread).toHaveBeenCalledTimes(1)
    expect(sender.problem).toBeNull()
    expect(sender.shown('on')).toBe(true)
    await expect(runs[0]).resolves.toBe('ok')
  })

  it('a newer value does not wait for that read', async () => {
    const { sender, sends, answers } = control({ reread: () => new Promise(() => {}) })
    sender.set({ on: true })
    await answers[0].fail(noAnswer())
    sender.set({ on: false })
    await settle()
    expect(sends).toEqual([{ on: true }, { on: false }])
    await answers[1].ok()
    expect([sender.shown('on'), sender.problem]).toEqual([false, null])
  })

  it.each([
    ['not there', async () => ({ on: false, url: '' })],
    ['a read that failed', async () => null],
  ])('no answer and %s: a problem without a refusal, the switch back at the daemon\'s state; a state that comes to show it ends that', async (_n, reread) => {
    const { sender, answers, runs, push } = control({ reread })
    sender.set({ on: true })
    await answers[0].fail(noAnswer())
    expect(sender.problem).toEqual({ fields: ['on'] })
    expect(sender.shown('on')).toBe(false)
    await expect(runs[0]).resolves.toBe('failed')
    push({ on: true, url: '' })
    expect(sender.problem).toBeNull()
  })

  it('a refused on or off ends once the state holds what was asked, not at any other state', async () => {
    const { sender, answers, push } = control()
    sender.set({ on: true })
    await answers[0].fail(refused())
    push({ on: false, url: 'https://other' })
    expect(sender.problem).toMatchObject({ fields: ['on'], refusal: { code: 'INVALID_ARGUMENT' } })
    push({ on: true, url: '' })
    expect(sender.problem).toBeNull()
  })

  it('also when the state held it before the refusal came', async () => {
    const { sender, answers, runs, push } = control()
    sender.set({ on: true })
    push({ on: true, url: '' })
    await answers[0].fail(refused())
    expect([sender.shown('on'), sender.problem]).toEqual([true, null])
    // It has what was asked: no failure to tell anyone.
    await expect(runs[0]).resolves.toBe('ok')
  })

  it('a refused on right after an off landed is a problem, though the state before both still says on', async () => {
    const { sender, answers, push, daemon } = control()
    push({ on: true, url: '' })
    sender.set({ on: false })
    await answers[0].ok()
    sender.set({ on: true })
    await answers[1].fail(refused())
    expect(daemon.saved).toMatchObject({ on: true })
    expect([sender.shown('on'), sender.problem?.fields]).toEqual([false, ['on']])
  })

  it('refused with its value: the on alone in the state does not end it', async () => {
    const { sender, answers, push } = control()
    sender.set({ on: true, url: 'nope' })
    await answers[0].fail(refused())
    push({ on: true, url: '' })
    expect(sender.problem?.fields).toEqual(['on', 'url'])
    expect(sender.shown('url')).toBe('nope')
  })

  // ADR-0548 decision 3: what waits for the switch reads this problem.
  it.each([
    ['refused', refused],
    ['not answered', noAnswer],
  ])('%s on with its value: a state that holds the value alone does not end it, one that holds both does', async (_n, error) => {
    const { sender, answers, push } = control()
    sender.set({ on: true, url: '' })
    await answers[0].fail(error())
    push({ on: false, url: '' })
    expect(sender.problem?.fields).toEqual(['on', 'url'])
    expect([sender.shown('on'), sender.pending()]).toEqual([false, false])
    push({ on: true, url: '' })
    expect(sender.problem).toBeNull()
  })

  // ADR-0548 decision 3
  it('the value sent again alone leaves the problem of the on that did not land, whatever becomes of the value', async () => {
    const { sender, sends, answers, push } = control()
    sender.set({ on: true, url: 'https://a' })
    await answers[0].fail(refused())
    const { problem } = sender
    sender.commit(true)
    expect(sends[1]).toEqual({ url: 'https://a' })
    // The same one, for who has taken it as read; why is open again.
    expect(sender.problem).toBe(problem)
    expect(sender.problem).toEqual({ fields: ['on'] })
    await answers[1].fail(refused())
    expect(sender.problem).toMatchObject({ fields: ['on', 'url'], refusal: { code: 'INVALID_ARGUMENT' } })
    sender.commit(true)
    await answers[2].ok()
    expect(sender.problem).toEqual({ fields: ['on'] })
    push({ on: true, url: 'https://a' })
    expect(sender.problem).toBeNull()
  })

  it('a switch sent alone leaves the problem of its refused value, with what is wrong with it', async () => {
    const { sender, answers, push } = control()
    sender.set({ on: true, url: 'nope' })
    await answers[0].fail(refused())
    push({ on: true, url: '' })
    sender.set({ on: false })
    expect(sender.problem).toMatchObject({ fields: ['url'], refusal: { code: 'INVALID_ARGUMENT' } })
    await answers[1].ok()
    expect([sender.problem?.fields, sender.shown('url')]).toEqual([['url'], 'nope'])
  })

  it('no answer to a value alone: ends once the state holds it, not before', async () => {
    const { sender, answers, push } = control()
    sender.type('url', 'https://a')
    sender.commit()
    await answers[0].fail(noAnswer())
    push({ on: false, url: '' })
    expect(sender.problem).toEqual({ fields: ['url'] })
    push({ on: false, url: 'https://a' })
    expect(sender.problem).toBeNull()
    expect(sender.pending()).toBe(false)
  })

  it('a refused value the state comes to hold is not refused any more', async () => {
    const { sender, answers, push } = control()
    sender.type('url', 'https://a')
    sender.commit()
    await answers[0].fail(refused())
    push({ on: false, url: 'https://a' })
    expect(sender.problem).toBeNull()
    expect(sender.pending()).toBe(false)
    push({ on: false, url: 'https://b' })
    expect(sender.shown('url')).toBe('https://b')
  })

  it('a newer value goes on after a refusal, and an answer about the older one is no problem of the newer', async () => {
    const { sender, sends, answers, runs } = control()
    sender.type('url', 'nope')
    sender.commit()
    sender.type('url', 'https://good')
    sender.commit()
    await answers[0].fail(refused())
    expect(sends[1]).toEqual({ url: 'https://good' })
    expect(sender.problem).toBeNull()
    await answers[1].ok()
    await expect(runs[0]).resolves.toBe('ok')
    expect(sender.shown('url')).toBe('https://good')
  })
})

describe('a send that does not land with a newer one behind it', () => {
  const overlapping = async (first: Partial<Fields>, newer: Partial<Fields>) => {
    const c = control()
    c.sender.set(first)
    c.sender.set(newer)
    await c.answers[0].fail(refused())
    await c.answers[1].ok()
    return c.runs[0]
  }

  it('the run fails when a value of its own was lost, though the newer one landed', async () => {
    await expect(overlapping({ url: 'nope' }, { on: true })).resolves.toBe('failed')
    await expect(overlapping({ on: true, url: 'nope' }, { on: false })).resolves.toBe('failed')
  })

  it('it does not when the newer one stands for it, or the daemon has the rest', async () => {
    await expect(overlapping({ on: true }, { on: false })).resolves.toBe('ok')
    await expect(overlapping({ on: true, url: '' }, { on: false })).resolves.toBe('ok')
  })

  it('a later send that does stand for it ends it', async () => {
    const { sender, answers, runs } = control()
    sender.set({ url: 'nope' })
    sender.set({ on: true })
    await answers[0].fail(refused())
    sender.set({ url: 'https://good' })
    await answers[1].ok()
    await answers[2].ok()
    await expect(runs[0]).resolves.toBe('ok')
  })
})

describe('a state newer than the answer', () => {
  it('a state that came during the send and is not the old one stays: the value sent is not put over it', async () => {
    const { sender, answers, push } = control()
    sender.type('url', 'https://mine')
    sender.commit()
    push({ on: false, url: 'https://theirs' })
    await answers[0].ok()
    expect(sender.shown('url')).toBe('https://theirs')
  })

  it('also when that state held the sent value first and then went back', async () => {
    const { sender, answers, push } = control()
    sender.set({ on: true })
    push({ on: true, url: '' })
    push({ on: false, url: '' })
    await answers[0].ok()
    expect(sender.shown('on')).toBe(false)
  })

  it('a state from before the send, coming during it, does not hide the value that landed', async () => {
    const { sender, answers, push } = control()
    sender.set({ on: true })
    push({ on: false, url: 'https://other' })
    await answers[0].ok()
    expect(sender.shown('on')).toBe(true)
  })

  it('an answer that says the value in force shows that one', async () => {
    const { sender } = control({ send: async () => ({ url: 'https://in-force' }) })
    sender.type('url', 'https://mine')
    sender.commit()
    await settle()
    expect(sender.shown('url')).toBe('https://in-force')
  })
})

describe('a send that gives up before anything goes out', () => {
  /** A send that waits for `go`, then sends unless a newer value came. */
  function waiting() {
    const went: Partial<Fields>[] = []
    let go: () => void = () => {}
    const c = control({
      send: async (patch, superseded) => {
        await new Promise<void>(resolve => (go = resolve))
        if (superseded()) return NOT_SENT
        went.push(patch)
      },
    })
    return { ...c, went, go: async () => (go(), settle()) }
  }

  it('sees a newer value of its field; only that one goes, with what it does not replace', async () => {
    const { sender, went, go, runs } = waiting()
    sender.set({ on: true, url: 'https://a' })
    sender.set({ on: false })
    await go()
    expect(went).toEqual([])
    await go()
    expect(went).toEqual([{ on: false, url: 'https://a' }])
    expect([sender.shown('on'), sender.shown('url'), sender.problem]).toEqual([false, 'https://a', null])
    await expect(runs[0]).resolves.toBe('ok')
  })

  it('a newer value of another field does not supersede it', async () => {
    const { sender, went, go } = waiting()
    sender.set({ on: true })
    sender.set({ url: 'https://a' })
    await go()
    expect(went).toEqual([{ on: true }])
  })

  it('with nothing newer the switch is back at the daemon\'s state and typed text is not sent yet', async () => {
    const { sender, runs } = control({ send: async () => NOT_SENT })
    sender.set({ on: true, url: 'https://a' })
    await settle()
    expect([sender.shown('on'), sender.shown('url'), sender.pending(), sender.sending()]).toEqual([false, 'https://a', true, false])
    await expect(runs[0]).resolves.toBe('ok')
  })
})

// ADR-0586: in a block of the page a setting goes back to the saved value.
describe('a control that is off', () => {
  const offControl = () => {
    const made = control()
    const turn = (off: boolean) => {
      made.daemon.off = off
      if (off) made.sender.drop()
    }
    return { ...made, turn }
  }

  it('drops what was typed, and nothing sends it later: not a leave, not another field, not once it is on again', async () => {
    const { sender, sends, turn } = offControl()
    sender.type('url', 'https://a')
    turn(true)
    expect([sender.shown('url'), sender.pending()]).toEqual(['', false])
    sender.commit()
    turn(false)
    sender.commit(true)
    await settle()
    expect(sends).toEqual([])
  })

  it('drops a refused value with its problem', async () => {
    const { sender, answers, turn } = offControl()
    sender.type('url', 'https://a')
    sender.commit()
    await answers[0].fail(refused())
    expect(sender.problem).not.toBeNull()
    turn(true)
    expect([sender.shown('url'), sender.problem]).toEqual(['', null])
  })

  it.each([['url', 'https://a'], ['on', true]] as const)('a send of %s that comes back refused leaves nothing; one that lands stays', async (field, value) => {
    const { sender, answers, turn } = offControl()
    sender.set({ [field]: value })
    turn(true)
    expect(sender.shown(field)).toBe(value)
    await answers[0].fail(refused())
    expect([sender.shown(field), sender.problem]).toEqual([field === 'on' ? false : '', null])
    turn(false)
    sender.set({ [field]: value })
    turn(true)
    await answers[1].ok()
    expect(sender.shown(field)).toBe(value)
  })
})

describe('what a control that waits for this one reads', () => {
  it('commit(again) sends a refused value once more; plain commit does not', async () => {
    const { sender, sends, answers } = control()
    sender.type('url', 'https://a')
    sender.commit()
    await answers[0].fail(refused())
    sender.commit()
    expect(sends).toHaveLength(1)
    sender.commit(true)
    expect(sends).toHaveLength(2)
  })

  it('sending() and landed(): not landed while typed, sent or refused; landed once the daemon has it, or the text says the same', async () => {
    const { sender, answers } = control()
    expect([sender.sending(), sender.landed('url')]).toEqual([false, true])
    sender.type('url', 'default')
    expect(sender.landed('url')).toBe(true)
    sender.type('url', 'https://a')
    expect(sender.landed('url')).toBe(false)
    sender.commit()
    expect([sender.sending(), sender.landed('url')]).toEqual([true, false])
    await answers[0].fail(refused())
    expect([sender.sending(), sender.landed('url')]).toEqual([false, false])
    sender.commit(true)
    await answers[1].ok()
    await sender.idle()
    expect([sender.sending(), sender.landed('url')]).toEqual([false, true])
  })
})
