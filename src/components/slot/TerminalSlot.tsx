import { useRef, useEffect, useState } from 'react'
import { Terminal } from '@xterm/xterm'
import { FitAddon } from '@xterm/addon-fit'
import { WebglAddon } from '@xterm/addon-webgl'
import '@xterm/xterm/css/xterm.css'
import { agentClient } from '../../api/clientFactory'
import { handleKeydown } from '../../commands/keybindings'
import { FRAME_TAG_TERMINAL_BYTES } from '../../api/wsFrame'
import type { OutputSubscription, ViewPhase } from '../../api/agentClient'
import { isPhone } from '../../device/phone'
import { panTerminal } from '../../device/terminalPan'
import { SlotAbsenceCover } from './RuntimePanels'
import { useAgentAbsence } from './useAgentAbsence'

/** ADR-0546 decision 3: `--bg` and `--text` of the dark theme (`theme.css`), as literals: xterm paints on a canvas, and the terminal stays dark in every theme. */
const TERMINAL_BACKGROUND = '#1f1f1f'
const TERMINAL_FOREGROUND = '#ececec'

/** Rows kept in view under the cursor: an input box has a border and a status line below it. */
const ROWS_UNDER_CURSOR = 3

/** The size of the slot is taken after it rested this long, so a drag changes neither side. */
// ADR-0564 · ADR-0562
const RESIZE_REST_MS = 50

/**
 * What xterm is told of a Windows console: grown rows are added empty at the bottom instead of pulled out of the scrollback, as the console itself does. The build number is fixed, not
 * the real one: below 21376 xterm turns reflow off and guesses which lines are wrapped.
 */
// ADR-0564
const WINDOWS_CONSOLE = { backend: 'conpty', buildNumber: 21376 } as const

/**
 * RIS: xterm's own `reset()`, but in order with the bytes it already has. `Terminal.reset()` acts at once and leaves those bytes to be drawn into the empty screen. RIS also ends the
 * sequence or the character they may stop in the middle of. Bytes, not a string: only bytes end an unfinished UTF-8 character.
 */
// ADR-0564
const TERMINAL_RESET = new Uint8Array([0x1b, 0x63])

/** Every write to xterm goes through here. xterm throws while 50 MB wait to be parsed, and a throw would stop the flush of a replay halfway: the view would never go live. */
function writeTerminal(terminal: Terminal, data: Uint8Array | string, parsed?: () => void): void {
  try {
    terminal.write(data, parsed)
  } catch (e) {
    console.error('[TerminalSlot] terminal write failed:', e)
  }
}

/** Runs `change` once xterm has parsed the bytes it already has. A throw inside a write callback stops xterm's parser for good, so none leaves it. */
// ADR-0564
function whenParsed(terminal: Terminal, change: () => void): void {
  writeTerminal(terminal, '', () => {
    try {
      change()
    } catch (e) {
      console.error('[TerminalSlot] terminal change failed:', e)
    }
  })
}

interface TerminalSlotProps {
  /** Subscription key (ADR-0046) = slot id; two slots with the same agentId get independent subscriptions and progress. */
  viewId: string
  agentId: string | null
}

export default function TerminalSlot({ viewId, agentId }: TerminalSlotProps) {
  // ADR-0555: a phone shows the terminal at the size it has on the PC and sends none; no fit addon exists there. The slot scrolls over what is wider or higher.
  const phone = isPhone()
  const scrollerRef = useRef<HTMLDivElement>(null)
  const containerRef = useRef<HTMLDivElement>(null)
  const terminalRef = useRef<Terminal | null>(null)
  const fitAddonRef = useRef<FitAddon | null>(null)
  // ADR-0056: a WebGL seat only for a "visible slot"; on hide it is returned (loseContext+dispose) and this ref cleared. The Terminal instance (buffer/scrollback) stays alive; only the WebGL addon is attached and detached.
  const webglAddonRef = useRef<WebglAddon | null>(null)
  // ADR-0056: the GL context grabbed at attach time for deterministic seat return — releaseWebgl must not depend on containerRef.current (see its comment below).
  const glRef = useRef<WebGLRenderingContext | null>(null)
  const agentIdRef = useRef<string | null>(agentId)
  // The absent value the input guard reads — onData runs inside an xterm callback and cannot see re-rendered state, so the curtain value (agentUnavailable) is carried via a ref updated by the effect below.
  const unavailableRef = useRef(false)
  const resizeTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null)
  // The phase the subscription last announced — the basis of the overlay below; taken as the subscription decided it, not re-derived from registry·connection state (one control surface — ADR-0046 §5).
  const [phase, setPhase] = useState<ViewPhase | null>(null)
  // The same phase for `changeSize`, which runs outside a render.
  const phaseRef = useRef<ViewPhase | null>(null)
  /** The number of the newest size step; every step before it is void (`changeSize`). */
  const sizeStepRef = useRef(0)
  /** Whether this visible slot has the renderer it will be measured with: set after the WebGL attach attempt, failed or not, and cleared when the slot is hidden (`changeSize`). */
  const rendererSettledRef = useRef(false)
  /** `gone` below, for `changeSize` too. */
  const goneRef = useRef(false)

  useEffect(() => {
    agentIdRef.current = agentId
  }, [agentId])

  const { agent, gone, connected, unavailable: agentUnavailable } = useAgentAbsence(agentId, phase)
  // 0 = not known yet.
  const listedCols = phone ? (agent?.cols ?? 0) : 0
  const listedRows = phone ? (agent?.rows ?? 0) : 0
  const listedSizeRef = useRef({ cols: listedCols, rows: listedRows })
  listedSizeRef.current = { cols: listedCols, rows: listedRows }
  /** The listed size the phone's terminal was last told to take. Its own size can be another one: a replay passes through the sizes of the past. */
  // ADR-0567
  const takenSizeRef = useRef(listedSizeRef.current)

  // ★Input-blocking condition = curtain-raising condition★: the curtain (SlotUnavailableVeil) is pointer-events-none, so an xterm that kept focus keeps eating keys even with it up; blocking on exit alone lets input keep going out from a disconnected or subscription-dead slot behind a "gone" screen, and the failure is swallowed and seen as no response.
  useEffect(() => { unavailableRef.current = agentUnavailable }, [agentUnavailable])
  useEffect(() => { goneRef.current = gone }, [gone])

  // ★There are two unmeasurable branches★ — display:none (caught via offsetParent; ADR-0056 keep-alive) and a shown box with **even one axis** of width·height collapsed to 0. FitAddon divides the parent's computed width·height by the cell size xterm measured from the font,
  //   so a collapsed axis is pressed to the floor (2 columns · 1 row), and computed values under display:none are not real layout (measured, WebView2: a cell mounted hidden has computed width·height "100%", so fit() read 100px and produced 11×6;
  //   a cell visible then hidden keeps its previous grid because nobody calls fit() while hidden).
  // ★So the dimensions themselves are not inspected★: that grid cannot be told from a normal one by value, and after fit() cols/rows are neither 0 nor NaN (`@xterm/addon-fit` contract) — no outlier marker; so both branches drop out before fit().
  // An unmeasurable slot keeps its size and the PTY its own — a rule common to the xterm-based peers surveyed (docs/research/hidden-tab-terminal-subscription-survey-2026-09-25.md).
  // ☐ Not caught: a visible slot with a sound box whose cell size is still 0 — fit() is a no-op so the previous dimensions go out; no retry, the next layout or visibility event fixes it.
  const measurable = () => {
    const container = containerRef.current
    if (!container || container.offsetParent === null) return false
    const box = container.getBoundingClientRect()
    return box.width > 0 && box.height > 0
  }

  // ADR-0564 ── The one step that gives the terminal the slot's size ─────────────────────────────
  // ★Promise: the slot's size reaches xterm and the PTY here, together, and nowhere else★ (T-149) — a Windows console redraws its whole screen after a size change, and a `fit()` or a `resizePty` beside this step puts that redraw over old lines.
  //   When one side cannot change, neither does; the next event that lifts the obstacle runs the step again. Only a terminal whose agent is gone is fitted alone: no console is left to redraw.
  // ★The one exception is the `fit()` at mount★: nothing is drawn yet, so no line can be lost, and without facts from an older daemon it is what sizes the terminal.
  // Every guard is read when the bytes of before are parsed, not when the step is asked for: until then the slot can be hidden, cut off, or show another agent.
  // Only the newest step runs, so a size goes out once, and a step of before a replay never runs in the middle of it: the end of every replay asks for a new one.
  // While the 50 ms timer runs the size has not rested; the timer asks for the step.
  // The DOM renderer's cells are wider than WebGL's (7.619 against 7.2 px): before the attach attempt the slot would measure too few columns, send them, and lose wrapped lines when it takes the right ones. The end of `attachWebgl` asks for the step.
  // A size sent while a replay is awaited would change the PTY under bytes made for the old size, so the step after that replay does it. A replay that failed for good ('error') is not awaited: the living agent still has to learn the size.
  // If two visible slots view the same agent, the last sender wins.
  const changeSize = () => {
    const terminal = terminalRef.current
    const fitAddon = fitAddonRef.current
    if (!terminal || !fitAddon) return
    const step = ++sizeStepRef.current
    whenParsed(terminal, () => {
      const aid = agentIdRef.current
      if (terminalRef.current !== terminal || step !== sizeStepRef.current || !aid) return
      if (resizeTimerRef.current !== null || !rendererSettledRef.current) return
      if (agentClient.connectionState !== 'connected' || !measurable()) return
      const agentGone = goneRef.current
      const now = phaseRef.current
      if (now === null || now === 'buffering' || (now === 'detached' && !agentGone)) return
      fitAddon.fit()
      if (agentGone) return
      // Rejection sink — resize is fire-and-forget (Resize has no request_id): an agent killed just before refuses it, and its slot stays mounted (ADR-0148).
      void agentClient.resizePty(aid, terminal.cols, terminal.rows).catch(() => {})
    })
  }

  /** A phone's terminal takes the size the list has when the bytes of before are parsed. Not known (0): it keeps the one it has. */
  // ADR-0555 · ADR-0567
  const takeListedSize = (terminal: Terminal) =>
    whenParsed(terminal, () => {
      const { cols, rows } = listedSizeRef.current
      if (terminalRef.current === terminal && cols > 0 && rows > 0) terminal.resize(cols, rows)
    })

  const rowHeight = () => (containerRef.current?.offsetHeight ?? 0) / (terminalRef.current?.rows || 1)
  /** A phone's slot is often lower than the terminal, by the keyboard above all: as far up as the cursor stays in view. */
  const showCursor = () => {
    const scroller = scrollerRef.current
    const terminal = terminalRef.current
    if (!scroller || !terminal) return
    scroller.scrollTop = Math.max(0, (terminal.buffer.active.cursorY + 1 + ROWS_UNDER_CURSOR) * rowHeight() - scroller.clientHeight)
  }

  useEffect(() => {
    if (!containerRef.current) return
    // The WebGL/canvas renderer rasterizes glyphs with canvas 2D (ctx.font), which cannot resolve CSS var() — passing 'var(--font-terminal)' makes the font invalid and the screen black, so it is resolved to the real font string at creation (canvas rejected '13px var(--font-terminal)' → 10px sans-serif).
    const fontFamily =
      getComputedStyle(document.documentElement).getPropertyValue('--font-terminal').trim() || 'monospace'
    const term = new Terminal({
      fontFamily,
      fontSize: 13,
      // Only the default is a white blinking bar; opening it as a user setting was deferred — it would need an LLM control path too (CLAUDE.md 「LLM-우선 제어」). // hangul-ok
      // An unfocused slot is a bar too — the xterm default ('outline') draws the whole cell as an empty box, which conflicts with that choice.
      cursorStyle: 'bar',
      cursorInactiveStyle: 'bar',
      cursorBlink: true,
      theme: { background: TERMINAL_BACKGROUND, foreground: TERMINAL_FOREGROUND, cursor: '#ffffff' },
      ...(listedSizeRef.current.cols > 0 && listedSizeRef.current.rows > 0 ? listedSizeRef.current : {}),
    })
    takenSizeRef.current = listedSizeRef.current
    const fitAddon = phone ? null : new FitAddon()
    if (fitAddon) term.loadAddon(fitAddon)
    term.open(containerRef.current)
    // ADR-0505: the terminal's keymap entry (the window listener skips `.xterm` targets). Only a keydown is resolved, so keyup and
    //   keypress go to xterm as they are. A composing keydown goes to xterm too: xterm runs its IME check only after this hook, so
    //   the hook keeps its own guard although `classifyKeydown` also passes such a key. A consumed key returns false, which stops
    //   xterm's encoder, and has its default prevented, which stops the keypress and the textarea's `input` event, so it never
    //   reaches the PTY.
    term.attachCustomKeyEventHandler(e => {
      if (e.type !== 'keydown' || e.isComposing) return true
      return !handleKeydown(e)
    })
    // ADR-0056: the WebGL renderer is not attached at mount — it moved to the visibility-linked effect (keep-alive hidden tabs keep their Terminal instance, but WebGL seats (browser hard cap 16) go only to visible slots).
    // ADR-0564: the one exception to `changeSize`. Nothing is drawn yet, so no line can be lost; without facts from an older daemon this is what sizes the terminal its replay is drawn in.
    fitAddon?.fit()
    terminalRef.current = term
    fitAddonRef.current = fitAddon

    const ro = new ResizeObserver(entries => {
      // ADR-0056: when hidden (tab keep-alive = display:none) the container collapses to size 0 and RO fires; there is no size to take (`measurable`).
      //   Return early on the hidden signal and clear the pending timer. The signal is offsetParent===null (null with display:none on itself or any ancestor) — more robust than a collapsed contentRect 0 (no false positives from 1px · overflow residual size).
      const hidden =
        containerRef.current?.offsetParent === null ||
        (entries[0]?.contentRect.width === 0 && entries[0]?.contentRect.height === 0)
      if (hidden) {
        if (resizeTimerRef.current) {
          clearTimeout(resizeTimerRef.current)
          resizeTimerRef.current = null
        }
        return
      }
      if (fitAddon === null) {
        showCursor()
        return
      }
      // ADR-0564: only the timer is started here — the terminal keeps its layout until the size rests.
      if (resizeTimerRef.current) clearTimeout(resizeTimerRef.current)
      resizeTimerRef.current = setTimeout(() => {
        resizeTimerRef.current = null
        changeSize()
      }, RESIZE_REST_MS)
    })
    ro.observe(containerRef.current)
    const scroller = scrollerRef.current
    if (scroller) ro.observe(scroller)
    const endPan = scroller ? panTerminal(scroller, term, rowHeight) : null

    return () => {
      endPan?.()
      ro.disconnect()
      if (resizeTimerRef.current) clearTimeout(resizeTimerRef.current)
      resizeTimerRef.current = null // The refs outlive a StrictMode remount, and `changeSize` waits for a timer that is set.
      // ADR-0056: Terminal dispose alone does not free the GPU seat until GC (see the releaseWebgl comment below).
      releaseWebgl()
      term.dispose()
      terminalRef.current = null
      fitAddonRef.current = null
    }
  }, [])

  // ADR-0056 ── Deterministic return of the WebGL seat ────────────────────────────────
  // ★load-bearing invariant★: xterm's `WebglAddon.dispose()` only detaches the canvas/layer from the DOM and does not call `WEBGL_lose_context.loseContext()` (source checked: WebglRenderer has no loseContext),
  //   so with dispose alone the GPU context seat stays occupied until GC (non-deterministic) → past the browser hard cap 16 old contexts are lost (ref: PixiJS #8215). So *before* dispose we call loseContext() ourselves.
  // ★Why grab the context at attach time (glRef)★: React clears the host ref (containerRef) to null in the commit's mutation phase — *before* the passive effect cleanup where releaseWebgl runs on unmount; scanning containerRef.current
  //   on the unmount path would find null, skip the canvas loop, never call loseContext, and leak the seat until GC (closing a tab/slot is exactly the path that needs the return). So at attach time (right after loadAddon succeeds) the GL context is
  //   grabbed into glRef and loseContext is called with it — it survives ref-null and DOM removal. (A detached canvas's context stays valid until lose/dispose; optional chaining throughout + try-catch — never throws if the context cannot be obtained.)
  const releaseWebgl = () => {
    rendererSettledRef.current = false
    const addon = webglAddonRef.current
    if (!addon) return
    try {
      glRef.current?.getExtension('WEBGL_lose_context')?.loseContext()
    } catch {
      // A loseContext failure is not fatal — dispose carries on (the seat is eventually freed by GC at least).
    }
    addon.dispose()
    webglAddonRef.current = null
    glRef.current = null
  }

  // ADR-0056 ── Visibility-linked WebGL lifecycle ──────────────────────────────────────────
  // Only a visible slot holds a WebGL seat. Under keep-alive (tab hidden = display:none) IO reports a hidden target as not-intersecting and fires on transition.
  //   ★Initial-hidden caution★: mounted in a hidden tab, the first observe() callback is already not-intersecting, so do not assume the first callback means visible — a slot mounted hidden creates no WebGL until its first "visible" callback (saves seats).
  useEffect(() => {
    const container = containerRef.current
    if (!container) return

    const attachWebgl = () => {
      const term = terminalRef.current
      if (webglAddonRef.current || !term) return
      // WebGL renderer — the DOM renderer does not support customGlyphs, so block/box-drawing characters go to the font and at fractional DPI (non-integer rowHeight) the top pixel of the first row gets shaved; WebGL draws them itself
      // (research: xterm.js #2409/#3807/#967). On unsupported/context loss it falls back to DOM automatically.
      // ★Partial-creation leak defense★: if new WebglAddon() already grabbed a GL context and then loadAddon etc. throws, an addon not disposed in catch leaks the seat and a second addon attaches at the next "visible" —
      //   so the reference is kept outside try and disposed in catch. The ref is set only on full success.
      let webgl: WebglAddon | undefined
      try {
        webgl = new WebglAddon()
        // On context loss (seat eviction etc.): reactive DOM fallback; the addon is dropped and the ref cleared so it can be reattached at the next "visible".
        webgl.onContextLoss(() => {
          webgl?.dispose()
          if (webglAddonRef.current === webgl) {
            webglAddonRef.current = null
            glRef.current = null
          }
        })
        term.loadAddon(webgl)
        webglAddonRef.current = webgl
        // ADR-0056: grab the GL context for deterministic return now (container live·visible), so unmount's releaseWebgl can call loseContext without containerRef (see the releaseWebgl comment). Among the canvases the addon appended, find the one whose WebGL(2) context can be grabbed (version-robust, independent of layer class names; the 2d atlas canvas returns null and is skipped).
        const container = containerRef.current
        if (container) {
          for (const canvas of container.querySelectorAll('canvas')) {
            const gl =
              (canvas.getContext('webgl2') as WebGLRenderingContext | null) ??
              (canvas.getContext('webgl') as WebGLRenderingContext | null)
            if (gl) {
              glRef.current = gl
              break
            }
          }
        }
        // The refresh lets the newly attached GPU renderer draw the current buffer at once.
        // If rows===0 (before measurement etc.), refresh(0, -1) results and is meaningless/misbehaves → refresh only when rows>0.
        if (term.rows > 0) term.refresh(0, term.rows - 1)
      } catch (e) {
        // WebGL unsupported/load failure → DOM renderer fallback. A partially created addon must be disposed (no seat leak or duplicate attach); warn, or a silently disabled clipping fix would go unnoticed.
        webgl?.dispose()
        console.warn('[TerminalSlot] WebGL disabled → falling back to the DOM renderer', e)
      }
      // ADR-0564: the size this slot could not take before now, hidden or without its renderer. ★Not inside the try, and behind the dispose★: a slot whose attach failed needs its size too (T-149), measured with the DOM renderer it falls back to.
      rendererSettledRef.current = true
      changeSize()
    }

    const io = new IntersectionObserver(entries => {
      for (const entry of entries) {
        const visible = entry.isIntersecting && entry.intersectionRatio > 0
        if (visible) attachWebgl()
        else releaseWebgl() // The DOM renderer takes over automatically (nothing is drawn anyway since it is not visible).
      }
    })
    io.observe(container)

    return () => io.disconnect()
  }, [])

  useEffect(() => {
    const terminal = terminalRef.current
    if (!agentId || !terminal) return

    let sub: OutputSubscription | null = null
    let cancelled = false

    writeTerminal(terminal, TERMINAL_RESET) // C2: StrictMode duplicate prevention
    phaseRef.current = null
    setPhase(null) // The phase of a new subscription is set again by that subscription's notification.
    const lastSeq = { current: -1 } // T-2/G-2: seq dedup (component defense — the client also dedups internally)

    agentClient
      .subscribeOutput(
        viewId,
        agentId,
        chunk => {
          if (cancelled) return
          if (chunk.seq <= lastSeq.current) return
          lastSeq.current = chunk.seq
          // ★tag gate (S15/ADR-0045)★: this slot writes only terminal raw bytes (tag0) to xterm; tag1 (StructuredEvent JSON) is ignored — symmetric with RichSlot ignoring tag0.
          //   A terminal slot attached to a structured agent (renderModeOverride · multiple subscriptions) or a wiring bug leaking tag1 into the shared stream would otherwise print JSON bytes into xterm. seq was already advanced above (one seq space), so skipping tag1 keeps dedup consistent.
          if (chunk.tag !== FRAME_TAG_TERMINAL_BYTES) return
          writeTerminal(terminal, chunk.bytes) // Decoding ends inside the client (transport encapsulation)
        },
        // The screen is not touched on a phase — 'buffering' includes same-incarnation resume, so clearing there would flicker a briefly disconnected slot every time. The value is used only for the absent curtain and the size step.
        state => {
          if (cancelled) return
          phaseRef.current = state
          setPhase(state)
          // On 'live' the replay is written: the step runs once it is parsed. No other step comes after an attach (ADR-0036 · ADR-0035: the daemon does not know the slot, so the slot tells its size), a reattach (the PTY of a restored agent starts at the daemon's 80×24) and a reconnect — but a slot not seen yet takes its size at the end of `attachWebgl`.
          if (state === 'live' || state === 'error') changeSize()
          // The replay is written by now but not parsed: only after that the terminal can leave its last size, and the cursor is where the program left it.
          if (phone && state === 'live') {
            takeListedSize(terminal)
            whenParsed(terminal, showCursor)
          }
        },
        // ★The clearing callback must be passed in all three slots (canonical statement — DomSlot·RichSlot mirror this place)★: right after calling it the router delivers another incarnation's full replay in the same tick and drops the progress cursor.
        //   Without it only the cursor goes back to 0 while the screen holds the previous incarnation, so the replay is drawn over it with no error anywhere. The screen and this local guard are cleared **together** — guard only: content piles up; screen only: frames renumbered from 0 are all dropped and it stays blank.
        //   The guard filters what is handed over from here on, so it is cleared at once; the screen is cleared behind the bytes handed over before.
        () => {
          if (cancelled) return
          writeTerminal(terminal, TERMINAL_RESET)
          lastSeq.current = -1
        },
        // ADR-0564: the bytes that follow were made for this size, so they are drawn at it; the slot's size, a phone's listed one (ADR-0555), comes after them ('live' above). The option and `resize` act at once, so both wait for the bytes of before.
        pty => {
          if (cancelled) return
          whenParsed(terminal, () => {
            if (cancelled) return
            terminal.options.windowsPty = pty.conpty ? WINDOWS_CONSOLE : {}
            terminal.resize(pty.cols, pty.rows)
          })
        },
        // ADR-0567: the console's size changed here. The bytes of before are still to be parsed at the old one, so the change waits for them too. Not a step of `changeSize`: nothing is sent.
        (cols, rows) => {
          if (cancelled) return
          whenParsed(terminal, () => {
            if (!cancelled) terminal.resize(cols, rows)
          })
        },
      )
      .then(handle => {
        if (cancelled) {
          handle.unsubscribe()
          return
        }
        sub = handle
      })
      // Not the way a missing connection or agent shows: those are phases.
      .catch((e: unknown) => console.error('[TerminalSlot] subscribe failed:', e))

    return () => {
      cancelled = true
      // ADR-0046: detaches this view's callback only — the window's output Channel stays (`tauriTransport.ts`) and no wire Unsubscribe is sent from here.
      sub?.unsubscribe()
    }
    // ★The incarnation (epoch) is not in this trigger★: clearing the screen is onReset alone. Mixed in here, every span where the value wavers (re-spawn, daemon restart) would replace the whole subscription, so **before the replay arrives** the reset above erases the screen (the daemon ring is already gone — no recovery),
    //   and the replacement loses the incarnation marker so the rotation decision (protocolClient.observeRoster, ADR-0164) cannot stand.
    // viewId included — it is the subscription key (ADR-0046) so a change resubscribes (in practice key=viewId so a slot swap is a remount).
  }, [viewId, agentId])

  // ADR-0555: the size on the PC changed. What this terminal holds was drawn for the old size — so all of it is asked for
  //   again and drawn once more. The old picture stays until the output is here (`replayView`).
  // ADR-0567: compared with the listed size taken last, not with the terminal's: while a replay is parsed that is one of the past, which can equal the new one.
  // Below the subscription effect: with another agent in the slot, the subscription it asks for is already the new one.
  useEffect(() => {
    const terminal = terminalRef.current
    if (!terminal || listedCols <= 0 || listedRows <= 0) return
    const taken = takenSizeRef.current
    if (taken.cols === listedCols && taken.rows === listedRows) return
    takenSizeRef.current = { cols: listedCols, rows: listedRows }
    takeListedSize(terminal)
    agentClient.replayView(viewId)
  }, [viewId, agentId, listedCols, listedRows])

  // A gone agent gets no replay, so nothing else fits its terminal: on mount, on a swap, when it ends, and after a reconnect (ADR-0564). Its phase is a trigger too: before the first one the step does nothing.
  // ★A reconnect has no step of its own★: a living agent's reconnect ends in a replay, and the step after it sends the size that was lost without a socket (ADR-0195). Connection state must not enter the subscription trigger above for it either.
  const detached = phase === 'detached'
  useEffect(() => {
    if (connected && gone) changeSize()
  }, [connected, gone, detached, agentId])

  useEffect(() => {
    const terminal = terminalRef.current
    if (!agentId || !terminal) return
    const disp = terminal.onData(data => {
      if (unavailableRef.current) return
      void agentClient.writeStdin(agentId, new TextEncoder().encode(data)).catch(() => {})
    })
    return () => disp.dispose()
  }, [agentId])

  return (
    <div
      // ADR-0526: the keymap's `terminal` area reads its `agentId` from here (`src/keymap/areas.ts`); the `.xterm` that xterm opens
      //   inside it is the area marker and the slot menu's key-label place (`SlotContextMenu.tsx`).
      data-agent-id={agentId ?? undefined}
      style={{
        width: '100%',
        height: '100%',
        position: 'relative',
        boxSizing: 'border-box',
        padding: '4px 8px',        // Terminal left/right margin (wezterm style). Inset by the margin → FitAddon computes cols/rows at that size.
        background: TERMINAL_BACKGROUND, // the margin is seamless
      }}
    >
      {phone ? (
        <div ref={scrollerRef} data-terminal-scroller="" style={{ width: '100%', height: '100%', overflow: 'auto', touchAction: 'pan-x' }}>
          <div ref={containerRef} style={{ width: 'max-content', minWidth: '100%' }} />
        </div>
      ) : (
        <div ref={containerRef} style={{ width: '100%', height: '100%' }} />
      )}
      {agentUnavailable && <SlotAbsenceCover agentId={agentId} connected={connected} phase={phase} />}
    </div>
  )
}
