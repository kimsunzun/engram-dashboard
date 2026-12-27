// Mounts the real RichSlot through its public props only.
import React from 'react'
import { createRoot } from 'react-dom/client'
import '@repo/src/index.css'
import RichSlot from '@repo/src/components/slot/RichSlot'
import { useAgentStore } from '@repo/src/store/agentStore'
import { FRAME_TAG_STRUCTURED_EVENT } from '@repo/src/api/wsFrame'
import { convoInfo, feed } from './fakeClient.js'
import { streamDeltas } from './conversation.js'

if (FRAME_TAG_STRUCTURED_EVENT !== 1) throw new Error('structured tag changed: update fakeClient.js')

const AGENT = 'rig-agent'
useAgentStore.getState().setAgents([{
  id: AGENT, name: 'rig', cwd: 'C:/rig', status: { type: 'Running' }, cols: 80, rows: 24, epoch: 1,
  capabilities: { input: {}, output: { structured: true }, control: { interrupt: true }, session: {}, model: {} },
}])
useAgentStore.getState().setProfiles([])

// ---- measurement ----
const now = () => performance.now()
/** After the next frame: the message posted from rAF runs once that frame's style, layout and paint are done on the main thread. */
const afterPaint = (cb) => requestAnimationFrame(() => {
  const ch = new MessageChannel()
  ch.port1.onmessage = () => { ch.port1.close(); cb(now()) }
  ch.port2.postMessage(0)
})
const painted = () => new Promise(afterPaint)
const idle = () => new Promise((r) => requestIdleCallback(r))
const notify = (m) => window.rigNotify && window.rigNotify(JSON.stringify(m))

const rec = { keys: [], events: [], longtasks: [] }
let cur = null
addEventListener('keydown', (e) => { cur = { keyTs: e.timeStamp, handlerAt: now(), key: e.key } }, true)
addEventListener('input', (e) => {
  const k = cur
  if (!k) return
  cur = null
  k.inputTs = e.timeStamp
  afterPaint((t) => { k.paintedAt = t; rec.keys.push(k); notify({ kind: 'painted', n: rec.keys.length }) })
}, true)
new PerformanceObserver((l) => {
  for (const e of l.getEntries())
    if (e.name === 'keydown' || e.name === 'input' || e.name === 'keypress')
      rec.events.push({ name: e.name, startTime: e.startTime, processingStart: e.processingStart, processingEnd: e.processingEnd, duration: e.duration })
}).observe({ type: 'event', durationThreshold: 16, buffered: true })
new PerformanceObserver((l) => {
  for (const e of l.getEntries()) rec.longtasks.push({ startTime: e.startTime, duration: e.duration })
}).observe({ type: 'longtask', buffered: true })

const viewport = () => document.querySelector('[data-radix-scroll-area-viewport]')
let snap = null
window.__rig = {
  rec,
  reset() { rec.keys.length = 0; rec.events.length = 0; rec.longtasks.length = 0 },
  info() {
    const v = viewport()
    return {
      ...convoInfo, domNodes: document.getElementsByTagName('*').length, conversationElements: v ? v.getElementsByTagName('*').length : 0,
      pre: document.querySelectorAll('.chat-markdown pre').length, tables: document.querySelectorAll('.chat-markdown table').length,
      katex: document.querySelectorAll('.katex').length, hljsSpans: document.querySelectorAll('.chat-markdown [class^="hljs"]').length,
      markdownBlocks: document.querySelectorAll('.chat-markdown').length, scrollHeight: v?.scrollHeight ?? null, follow: v?.dataset.scrollFollow,
      textareaDisabled: document.querySelector('textarea')?.disabled, unknownClientCalls: window.__rigUnknownCalls, inner: [innerWidth, innerHeight, devicePixelRatio],
      userAgent: navigator.userAgent,
    }
  },
  textareaCenter() { const r = document.querySelector('textarea').getBoundingClientRect(); return { x: r.x + r.width / 2, y: r.y + r.height / 2 } },
  async rafIntervals(n) { const t = []; for (let i = 0; i <= n; i++) t.push(await new Promise(requestAnimationFrame)); return t.slice(1).map((x, i) => x - t[i]) },
  // Opens the extra turn; not part of the measured window.
  openTurn() { feed({ type: 'Structured', kind: 'user', json: JSON.stringify({ type: 'text', text: 'One more question.', uuid: 'user-stream' }) }) },
  // Real cadence: one delta per ms-interval on an absolute schedule; late deltas run back to back, like queued transport events.
  async streamAtCadence(n, ms) {
    const deltas = streamDeltas(n)
    const t0 = now() + 50, lag = [], frames = []
    let on = true
    const tick = (t) => { frames.push(t); if (on) requestAnimationFrame(tick) }
    requestAnimationFrame(tick)
    await new Promise((done) => deltas.forEach((d, k) => setTimeout(() => {
      lag.push(now() - (t0 + k * ms)); feed(d); if (k === n - 1) done()
    }, t0 + k * ms - now())))
    await painted(); await painted()
    on = false
    const end = now()
    await idle()
    return { n, ms, wallMs: end - t0, scheduledMs: n * ms, lag, frames: frames.map((t) => t - t0), longtasks: rec.longtasks.map((x) => ({ ...x, startTime: x.startTime - t0 })) }
  },
  // One delta alone, resolved when the page has painted and gone idle.
  async feedOne(k, n) { this._d ??= streamDeltas(n); const t = now(); feed(this._d[k]); await painted(); const p = now(); await painted(); await idle(); return p - t },
  snapshotNodes() { const v = viewport(); snap = { pre: [...v.querySelectorAll('pre')], preChildren: [...v.querySelectorAll('pre *')], all: [...v.getElementsByTagName('*')] } },
  compareNodes() {
    const v = viewport(), kept = (a) => a.filter((e) => v.contains(e)).length
    const nowPre = [...v.querySelectorAll('pre')]
    const replaced = snap.all.filter((e) => !v.contains(e)), byTag = {}
    for (const e of replaced) byTag[e.tagName.toLowerCase()] = (byTag[e.tagName.toLowerCase()] ?? 0) + 1
    return { pre: { before: snap.pre.length, after: nowPre.length, sameNodeAtSameIndex: snap.pre.filter((e, i) => e === nowPre[i]).length },
      preChildren: { before: snap.preChildren.length, kept: kept(snap.preChildren) }, all: { before: snap.all.length, after: v.getElementsByTagName('*').length, kept: kept(snap.all) }, replacedByTag: byTag }
  },
}

createRoot(document.getElementById('root')).render(
  <React.StrictMode><div style={{ width: 900, height: 900 }}><RichSlot viewId="rig-view" agentId={AGENT} /></div></React.StrictMode>,
)
