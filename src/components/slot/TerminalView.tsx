// A terminal as it is drawn and typed into: xterm, the slot's size, the output, the keys, copy and paste — the same for the terminal of an agent (`TerminalSlot.tsx`)
//   and a plain one (`ShellTerminalSlot.tsx`), which are the two shells round it. It is given an id and knows neither the agents nor the terminals: whether the program
//   is gone, whether typing is off and what covers the screen is the shell's to say.

import { useEffect, useImperativeHandle, useRef, type ReactNode, type Ref } from 'react'
import { Terminal } from '@xterm/xterm'
import { FitAddon } from '@xterm/addon-fit'
import { WebglAddon } from '@xterm/addon-webgl'
import '@xterm/xterm/css/xterm.css'
import { agentClient } from '../../api/clientFactory'
import { handleKeydown, takesWhileComposing } from '../../commands/keybindings'
import type { StreamOwner, ViewPhase } from '../../api/agentClient'
import { isPhone } from '../../device/phone'
import { keepLongPress } from '../../device/terminalLongPress'
import { panTerminal } from '../../device/terminalPan'
import { useTerminalNote, type TerminalNote } from './terminal/terminalNote'
import { useTerminalPaste } from './terminal/useTerminalPaste'
import { useTerminalOutput, whenParsed } from './terminalOutput'

/** ADR-0546 decision 3: `--bg` and `--text` of the dark theme (`theme.css`), as literals: xterm paints on a canvas, and the terminal stays dark in every theme. */
const TERMINAL_BACKGROUND = '#1f1f1f'
const TERMINAL_FOREGROUND = '#ececec'

/** Rows kept in view under the cursor: an input box has a border and a status line below it. */
const ROWS_UNDER_CURSOR = 3

/** The size of the slot is taken after it rested this long, so a drag changes neither side. */
// ADR-0564 · ADR-0562
const RESIZE_REST_MS = 50

/**
 * A start waits this long for the slot to have a size, then it goes out without one: a slot in a hidden tab may not be shown for hours, and a phone sends none. A visible slot has
 * its size with the first frame it is drawn in (measured 0.02 to 0.08 s after the open).
 */
// ADR-0603 · unverified: the value is ours.
export const SLOT_SIZE_WAIT_MS = 1000

interface Size {
  cols: number
  rows: number
}

export interface TerminalViewHandle {
  /**
   * Runs `start`, which starts the program, once the daemon was told the size of this slot: it keeps the size for the start (`SLOT_SIZE_WAIT_MS` = without one). Returns what calls it
   * off while it still waits; a newer start and the unmount do that too. Only for a program that does not run.
   */
  startAtSlotSize(start: () => void): () => void
}

interface TerminalViewProps {
  ref?: Ref<TerminalViewHandle>
  /** Subscription key (ADR-0046) = slot id; two slots with the same id get independent subscriptions and progress. */
  viewId: string
  /** The agent or the plain terminal whose screen this is. */
  id: string | null
  owner: StreamOwner
  /** The size in the list, which a phone draws it at. 0 = not known yet. */
  listed: { cols: number; rows: number }
  /** No program is behind it that a size could be told to. */
  gone: boolean
  connected: boolean
  /** Nothing typed or pasted goes to the program. ★The same value that puts a cover or a note over the screen★: both let the keys through. */
  typingOff: boolean
  /** The program is a PowerShell, which answers Ctrl+V itself (`pasteRule.ts`). */
  powerShell: boolean
  /** The phase `onPhase` announced last. */
  phase: ViewPhase | null
  /** ★Must not change★: it is called from the render the subscription began in. */
  onPhase: (phase: ViewPhase | null) => void
  /** What stands under the last output of a program that is gone; `null` = nothing. */
  note?: TerminalNote | null
  /** What is typed while typing is off. */
  onKeysWhileOff?: (data: string) => void
  /** Drawn over the screen. */
  cover: ReactNode
}

export default function TerminalView({
  ref,
  viewId,
  id,
  owner,
  listed,
  gone,
  connected,
  typingOff,
  powerShell,
  phase,
  onPhase,
  note = null,
  onKeysWhileOff,
  cover,
}: TerminalViewProps) {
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
  const idRef = useRef<string | null>(id)
  // What the input guard reads — onData runs inside an xterm callback and cannot see re-rendered state.
  const typingOffRef = useRef(false)
  const keysWhileOffRef = useRef(onKeysWhileOff)
  const resizeTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null)
  // `phase` for `changeSize`, which runs outside a render.
  const phaseRef = useRef<ViewPhase | null>(null)
  /** The number of the newest size step; every step before it is void (`changeSize`). */
  const sizeStepRef = useRef(0)
  /** Whether this visible slot has the renderer it will be measured with: set after the WebGL attach attempt, failed or not, and cleared when the slot is hidden (`changeSize`). */
  const rendererSettledRef = useRef(false)
  /** `gone`, for `changeSize` too. */
  const goneRef = useRef(false)
  /** The start that waits for the slot's size (`startAtSlotSize`). */
  const waitingStartRef = useRef<{ start: () => void; bound: ReturnType<typeof setTimeout> } | null>(null)
  /** The size the program was started at from here, until this slot sends another one or is hidden (`changeSize`). */
  const startSizeRef = useRef<Size | null>(null)

  useEffect(() => {
    idRef.current = id
  }, [id])

  const listedCols = phone ? listed.cols : 0
  const listedRows = phone ? listed.rows : 0

  useEffect(() => { typingOffRef.current = typingOff }, [typingOff])
  useEffect(() => { keysWhileOffRef.current = onKeysWhileOff }, [onKeysWhileOff])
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
  //   When one side cannot change, neither does; the next event that lifts the obstacle runs the step again. Only a terminal whose program is gone is fitted alone: no console is left to redraw.
  // ★Two exceptions★. The `fit()` at mount: nothing is drawn yet, so no line can be lost, and without facts from an older daemon it is what sizes the terminal. And the size that goes
  //   out before a start (`startAtSlotSize`): there is no console yet, and xterm takes the size with the replay of the new one. The step after that replay then has nothing to say: ★the
  //   size the program was started at is not sent again★, because a console that is told a size while its shell starts can lose the prompt (ADR-0603). It is sent when the replay
  //   shows a console of another size (somebody else started the program or gave it a size, or this one was lost), and once the slot was hidden: no replay tells of a size that
  //   came meanwhile.
  // Every guard is read when the bytes of before are parsed, not when the step is asked for: until then the slot can be hidden, cut off, or show another program.
  // Only the newest step runs, so a size goes out once, and a step of before a replay never runs in the middle of it: the end of every replay asks for a new one.
  // While the 50 ms timer runs the size has not rested; the timer asks for the step.
  // The DOM renderer's cells are wider than WebGL's (7.619 against 7.2 px): before the attach attempt the slot would measure too few columns, send them, and lose wrapped lines when it takes the right ones. The end of `attachWebgl` asks for the step.
  // A size sent while a replay is awaited would change the PTY under bytes made for the old size, so the step after that replay does it. A replay that failed for good ('error') is not awaited: the living program still has to learn the size.
  // If two visible slots view the same program, the last sender wins.
  const changeSize = () => {
    startIfSized()
    const terminal = terminalRef.current
    const fitAddon = fitAddonRef.current
    if (!terminal || !fitAddon) return
    const step = ++sizeStepRef.current
    whenParsed(terminal, () => {
      const of = idRef.current
      if (terminalRef.current !== terminal || step !== sizeStepRef.current || !of) return
      if (resizeTimerRef.current !== null || !rendererSettledRef.current) return
      if (agentClient.connectionState !== 'connected' || !measurable()) return
      const programGone = goneRef.current
      const now = phaseRef.current
      if (now === null || now === 'buffering' || (now === 'detached' && !programGone)) return
      // After a replay this is the console's size, before the fit takes it away.
      const { cols, rows } = terminal
      fitAddon.fit()
      if (programGone) return
      const has = (size: Size | null) => size !== null && size.cols === terminal.cols && size.rows === terminal.rows
      if (has(startSizeRef.current) && has({ cols, rows })) return
      startSizeRef.current = null
      // Rejection sink — resize is fire-and-forget (Resize has no request_id): a program that ended just before refuses it, and its slot stays mounted (ADR-0148).
      void agentClient.resizePty(of, terminal.cols, terminal.rows).catch(() => {})
    })
  }

  // ADR-0603 ── A start at the slot's size ─────────────────────────────
  // Does not wait for the size to rest, as the step does: nothing can be drawn over, and the person waits for the prompt.
  const startIfSized = () => {
    if (waitingStartRef.current === null || !rendererSettledRef.current || !measurable()) return
    const size = fitAddonRef.current?.proposeDimensions()
    if (size !== undefined) startNow({ cols: size.cols, rows: size.rows })
  }

  const startNow = (size: Size | null) => {
    const waiting = waitingStartRef.current
    dropWaitingStart()
    const of = idRef.current
    if (waiting === null || of === null) return
    startSizeRef.current = size
    if (size === null) {
      waiting.start()
      return
    }
    // ★The start goes out only after the size did★: two calls into the shell at once can overtake each other. A size that was not sent is no reason not to start.
    const notSent = () => { startSizeRef.current = null }
    void agentClient.resizePty(of, size.cols, size.rows).catch(notSent).then(waiting.start)
  }

  const dropWaitingStart = () => {
    if (waitingStartRef.current !== null) clearTimeout(waitingStartRef.current.bound)
    waitingStartRef.current = null
  }

  useImperativeHandle(ref, () => ({
    startAtSlotSize: start => {
      dropWaitingStart()
      const waiting = { start, bound: setTimeout(() => startNow(null), SLOT_SIZE_WAIT_MS) }
      waitingStartRef.current = waiting
      startIfSized()
      return () => {
        if (waitingStartRef.current === waiting) dropWaitingStart()
      }
    },
  }), [])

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
      ...(listedCols > 0 && listedRows > 0 ? { cols: listedCols, rows: listedRows } : {}),
    })
    const fitAddon = phone ? null : new FitAddon()
    if (fitAddon) term.loadAddon(fitAddon)
    term.open(containerRef.current)
    const endLongPress = keepLongPress(containerRef.current)
    // ADR-0505: the terminal's keymap entry (the window listener skips `.xterm` targets). Only a keydown is resolved, so keyup and
    //   keypress go to xterm as they are. A composing keydown goes to xterm too, but for the copy and paste keys (`Command.whileComposing`): xterm sends the
    //   syllable at any other key than 229 and again when the IME ends it, so it would stand there twice. A consumed key returns false,
    //   which stops xterm's encoder, and has its default prevented (but for a `keepsDefault` command), which stops the keypress and the textarea's
    //   `input` event, so it never reaches the PTY. An unbound one of them with Shift is kept from xterm for the same reason while a syllable is composed:
    //   xterm makes nothing of it but that second syllable. The browser's paste on a paste key is dropped (`heldKeyIsUnbound`).
    term.attachCustomKeyEventHandler(e => {
      if (e.type !== 'keydown' || (e.isComposing && !takesWhileComposing(e))) return true
      return !handleKeydown(e) && !(e.isComposing && e.shiftKey)
    })
    // ADR-0056: the WebGL renderer is not attached at mount — it moved to the visibility-linked effect (keep-alive hidden tabs keep their Terminal instance, but WebGL seats (browser hard cap 16) go only to visible slots).
    // ADR-0564: one of the two exceptions of `changeSize`. Nothing is drawn yet, so no line can be lost; without facts from an older daemon this is what sizes the terminal its replay is drawn in.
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
      endLongPress()
      endPan?.()
      ro.disconnect()
      if (resizeTimerRef.current) clearTimeout(resizeTimerRef.current)
      dropWaitingStart()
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
    startSizeRef.current = null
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
        console.warn('[TerminalView] WebGL disabled → falling back to the DOM renderer', e)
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

  const paste = useTerminalPaste({ terminalRef, containerRef, agentIdRef: idRef, unavailableRef: typingOffRef, gone, powerShell })
  const noted = useTerminalNote({ terminalRef, viewId, note })

  useTerminalOutput({
    terminalRef,
    viewId,
    agentId: id,
    owner,
    listedCols,
    listedRows,
    listIsCurrent: phone,
    onOutput: noted.onOutput,
    onReset: noted.onReset,
    onPhase: (state, epoch) => {
      phaseRef.current = state
      onPhase(state)
      paste.notePhase(state, epoch)
      noted.onPhase(state)
      // On 'live' the replay is written: the step runs once it is parsed. No other step comes after an attach (ADR-0036 · ADR-0035: the daemon does not know the slot, so the slot tells its size), a reattach (the PTY of a restored agent starts at the daemon's 80×24) and a reconnect — but a slot not seen yet takes its size at the end of `attachWebgl`.
      if (state === 'live' || state === 'error') changeSize()
      // Only once the replay is parsed the cursor is where the program left it.
      if (phone && state === 'live' && terminalRef.current) whenParsed(terminalRef.current, showCursor)
    },
  })

  // A program that is gone gets no replay, so nothing else fits its terminal: on mount, on a swap, when it ends, and after a reconnect (ADR-0564). Its phase is a trigger too: before the first one the step does nothing.
  // ★A reconnect has no step of its own★: a living program's reconnect ends in a replay, and the step after it sends the size that was lost without a socket (ADR-0195). Connection state must not enter the subscription trigger (`terminalOutput.ts`) for it either.
  const detached = phase === 'detached'
  useEffect(() => {
    if (connected && gone) changeSize()
  }, [connected, gone, detached, id])

  useEffect(() => {
    const terminal = terminalRef.current
    if (!id || !terminal) return
    const disp = terminal.onData(data => {
      if (typingOffRef.current) {
        keysWhileOffRef.current?.(data)
        return
      }
      // A refused key is not told, a refused paste is.
      const refused = paste.refused.current ?? (() => {})
      void agentClient.writeStdin(id, new TextEncoder().encode(data)).catch(refused)
    })
    return () => disp.dispose()
  }, [id])

  return (
    <div
      // ADR-0526: the keymap's `terminal` area reads its `agentId` from here (`src/keymap/areas.ts`), so a plain terminal has none: a key row for an agent is no
      //   row for it. The `.xterm` that xterm opens inside it is the area marker and the slot menu's key-label place (`SlotContextMenu.tsx`).
      data-agent-id={owner === 'agent' ? (id ?? undefined) : undefined}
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
      {cover}
      {paste.dialog}
    </div>
  )
}
