// Stands in for src/api/clientFactory.ts (swapped by build.mjs). No Tauri, no daemon.
import { conversation } from './conversation.js'

const enc = new TextEncoder()
const turns = Number(new URLSearchParams(location.search).get('turns') ?? '0')
const convo = conversation(turns)
export const convoInfo = { turns, items: convo.items, mdChars: convo.mdChars, events: convo.ev.length }

let onChunkRef = null
let seq = 0
export function feed(ev) {
  onChunkRef({ seq: seq++, tag: 1 /* FRAME_TAG_STRUCTURED_EVENT */, bytes: enc.encode(JSON.stringify(ev)) })
}

const known = {
  connectionState: 'connected',
  onConnectionStateChange(cb) { cb('connected'); return () => {} },
  async subscribeOutput(_viewId, _agentId, onChunk, onState, _onReset) {
    onChunkRef = onChunk
    seq = 0
    onState?.('buffering')
    queueMicrotask(() => {
      for (const ev of convo.ev) feed(ev)
      onState?.('live', { continuesConversation: false, epoch: 1 })
      window.__rigDelivered = true
    })
    return { unsubscribe() {} }
  },
  async listQueuedInputs() { return { inputs: [], as_of_seq: null, epoch: 1, stopped_after_error: false } },
  async writeStdin() {},
  async interruptAgent() {},
  async resizePty() {},
}
window.__rigUnknownCalls = []
export const agentClient = new Proxy(known, {
  get(t, k) {
    if (k in t || typeof k === 'symbol' || k === 'then') return t[k]
    window.__rigUnknownCalls.push(String(k))
    return String(k).startsWith('on') ? () => () => {} : async () => undefined
  },
})
export const getAgentClient = () => agentClient
export const getDaemonControl = () => ({})
export const attachDaemonAtBoot = async () => {}
export const waitForTransportInit = async () => {}
