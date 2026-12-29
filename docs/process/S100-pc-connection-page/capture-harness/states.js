// Fake shell (window.__TAURI_INTERNALS__) + made-up states for the app's real main.tsx. Nothing here talks to a daemon.
// Field values follow crates/engram-dashboard-daemon/src/link/peer/commands.rs (list, app_state, request_row) and approvals/text.rs (Korean words).
const q = new URLSearchParams(location.search)
const NOW = Date.now(), MIN = 60000, HOUR = 60 * MIN
const ID = {
  me:      '3f9a61c2d84e07b5a1639ce04b7f52d86ec01d7a94b3f8257c6e10ad38f2b947',
  laptop:  'b71e40d95c2f8a63e8047d1bf6935ca20d4e7f81c6b259a37f1408ed52c96b3a',
  office:  '08d2f7b46a91ce35927be0f14dc8635af10b9e27835d46cce4a7125f9b30d86e',
  studio:  'e52c983b17f04da6c4710b8e3fd962a59a86f03ec17b4d28065be9d17c4fa213',
  knock:   '6b90ce1f427d85a3f3e81c5709ab64d2187fd3c0e6945b2ad0c7836e1f5ab429',
  near:    'd4071ea8b3c6592f5e9b20fc71483da60cf5798ae21d3b64967ea08c41b7d530',
}
const AG = { builder: '6f1c2a90-41b7-4c1e-9d52-7be0a3f41c08', reviewer: 'a83d5e17-0c92-4f6b-8e31-29c4d7b05f6a', docs: 'c0572b9e-68fd-4a13-b7c4-e51f0d9a8236' }
const group = id => id.match(/.{4}/g).join(' ')

const net = o => ({ enabled: true, lan: true, relay_on: true, relay: 'default', direct: false, port: null, listen_port: 47120, lookup_on: false, address_lookup: 'default', lan_name: null, ...o })
const pc = (name, o) => ({ id: ID[name], name, address: null, online: 'offline', warning: null, directory: 'unknown', agents: [], last_connected_ms: null, route: null, address_in_use: null, ...o })
const laptop = (o = {}) => pc('laptop', { online: 'online', directory: 'connected', last_connected_ms: NOW - 40 * MIN, route: 'direct', address_in_use: '192.168.0.23:52814', ...o })
const office = (o = {}) => pc('office', { online: 'refused', ...o })
const studio = (o = {}) => pc('studio', { online: 'offline', last_connected_ms: NOW - 3 * HOUR, ...o })
const KNOCK_ACTION = 'PCs not on the trusted list tried to link (knocks) — a human pairs one only after its owner confirms its ID another way; an unknown ID is not a reason to add it (peer.ignore --id hides one until the daemon restarts)'
const state = o => ({ state: 'ready', reason: null, id: ID.me, addresses: ['192.168.0.10:51377'], network: net(), name: 'my-pc', endpoint: 'up', endpoint_error: null, pcs: [], knocks: [], phone_access: false, phones: [], nearby: [], requests: [], actions: [], ...o })
const onList = o => state({
  pcs: [laptop(), office(), studio()],
  // No name: a knock's name is the one that ID announces on the same network (knock_row), and this one came over the relay.
  knocks: [{ kind: 'pc', id: ID.knock, name: null, count: 2, last_at_ms: NOW - 4 * MIN }],
  // The daemon's own name for a PC whose computer name cannot be read (trusted::lan_name): PC- and the ID end.
  nearby: [{ id: ID.near, name: 'PC-' + ID.near.slice(-8), addresses: ['192.168.0.31:50962'], last_seen_ms: NOW - 20000 }],
  actions: [KNOCK_ACTION], ...o })

// approvals/text.rs, Korean
const request = ({ id, kind, summary, title, changes, compare_id = null, consequence, notes = [], details }) => {
  const line = c => (c.label ? c.label + ': ' : '') + (c.from != null ? c.from + ' → ' : '') + c.to
  const det = [...details, { label: '에이전트', value: AG.builder.slice(0, 8) + '… · "builder"' }, { label: '요청 번호', value: id }]
  const blocks = [[...changes.map(line), ...(compare_id ? ['PC ID: ' + compare_id] : [])].join('\n'), consequence, notes.join('\n'), det.map(d => d.label + ': ' + d.value).join('\n')]
  return { request: id, kind, summary, agent_id: AG.builder, agent_name: '"builder"', origin: null, asked_at_ms: NOW - 5000, expires_in_s: 86395, title: 'Engram — 승인 필요', heading: title,
    lines: blocks.filter(b => b !== '').join('\n\n').split('\n'), popup: true, title_text: title, changes, consequence, notes, details: det, compare_id, put_off: false, presentation: 1, takes_yes: true }
}
const askAdd = request({ id: '9c41e07ab52d', kind: 'add', summary: 'add PC "studio" (' + group(ID.studio) + ')',
  title: '「builder」 에이전트가 PC를 추가하려고 합니다',
  changes: [{ label: 'PC 이름', from: null, to: '"studio"' }, { label: '직접 주소', from: null, to: '없음' }],
  compare_id: group(ID.studio),
  consequence: '허용하면 신뢰 PC 목록에 추가됩니다. 해당 PC가 현재 PC에 연결하고 현재 PC의 에이전트에게 메일을 보낼 수 있습니다. 해당 PC에 표시된 ID와 같은지 확인하세요.', details: [] })
const askRename = request({ id: '27f0b8d3e61c', kind: 'rename', summary: 'rename PC ' + group(ID.laptop) + ' to "studio"',
  title: '「builder」 에이전트가 「laptop」 PC의 이름을 바꾸려고 합니다',
  changes: [{ label: '', from: '"laptop"', to: '"studio"' }],
  consequence: '허용하면 메일 주소도 바뀝니다. 에이전트@laptop(으)로는 더 이상 메일을 보낼 수 없습니다.', details: [{ label: 'PC ID', value: group(ID.laptop) }] })
const asked = r => state({ pcs: [laptop(), office()], requests: [r], actions: ["1 request(s) from agents wait for a human's answer (the app or the dialog) — agents cannot answer them"] })

const STATES = {
  'plain': () => state({ pcs: [laptop(), office(), studio()], nearby: [{ id: ID.near, name: 'PC-' + ID.near.slice(-8), addresses: ['192.168.0.31:50962'], last_seen_ms: NOW - 20000 }] }),
  'blocked': () => state({ state: 'list_changed_outside', endpoint: 'off', addresses: [], network: net({ relay_on: true }), pcs: [laptop({ online: 'offline', directory: 'disconnected', route: null, address_in_use: null, last_connected_ms: NOW - 26 * HOUR })] }),
  'on-list': () => onList(),
  'on-methods': () => onList({ network: net({ direct: true, lookup_on: true }) }),
  'on-empty': () => state({ network: net({ relay_on: false }) }),
  'add': () => state({ network: net({ direct: true }), pcs: [laptop(), office()] }),
  'edit': () => state({ pcs: [laptop(), office(), studio({ online: 'online', directory: 'connected', route: 'relay', last_connected_ms: NOW - 12 * MIN })] }),
  'tree': () => state({ pcs: [laptop(), office({ online: 'offline', directory: 'disconnected', last_connected_ms: NOW - 2 * HOUR })] }),
  'approval-add': () => asked(askAdd),
  'approval-rename': () => asked(askRename),
  // Turned off again after use: the methods keep their switches (NetworkPatch enabled:false), no endpoint, no address, nothing nearby.
  'link-off': () => state({ network: net({ enabled: false }), endpoint: 'off', addresses: [], pcs: [laptop({ online: 'offline', directory: 'disconnected', route: null, address_in_use: null, last_connected_ms: NOW - 26 * HOUR })] }),
}
const scenario = q.get('s') ?? 'on-list'
let peer = STATES[scenario]()
const agentsOf = { pcs: peer.pcs.map(p => ({ id: p.id, omitted: 0, agents: p.name === 'laptop'
  ? [{ name: 'planner', id: '1d7e4b02-93ac-4f58-a6e0-5c2b81f7d934', state: 'live' }, { name: 'tester', id: '84b0c6f1-2e5d-47a9-9b13-d07fe3a5c628', state: 'live' }, { name: 'writer', id: 'f29a5d38-71c4-4be6-80d7-36e1b90c4fa5', state: 'sleeping' }]
  : p.name === 'office' && p.directory !== 'unknown' ? [{ name: 'archive', id: '5ce81a47-d6b3-4902-bf7a-18d40e6c93b2', state: 'sleeping' }] : [] })) }

// ── this PC's agents ──
const caps = { input: { raw: false, message: true, attachment: true }, output: { terminal_bytes: false, structured: true, markdown: true, tool_events: true, usage: true }, control: { resize: false, interrupt: true, cancel: false, graceful_shutdown: true }, session: { resume: true, snapshot: true, cwd_env: true }, model: { select: true, temperature: false, max_tokens: false } }
const agent = (id, name) => ({ id, name, cwd: 'C:/work/' + name, status: { type: 'Running' }, cols: 120, rows: 30, epoch: 7, capabilities: caps })
const profile = (id, name, parent) => ({ id, name, display_name: name, parent_id: parent, command: { kind: 'Harness', harness: 'claude', mode: 'StreamJson', extra_args: [] }, cwd: 'C:/work/' + name, env: [], backend_session_id: null, old_session_ids: [], epoch: 7, auto_restore: false, restart_policy: 'Never', restart_count: 0, failed_reason: null, last_failure: null, last_failure_reason: null, created_at: NOW - 48 * HOUR, last_active: NOW - HOUR, last_start_at: NOW - HOUR })
const agents = [agent(AG.builder, 'builder'), agent(AG.reviewer, 'reviewer')]
const profiles = [profile(AG.builder, 'builder', null), profile(AG.reviewer, 'reviewer', AG.builder), profile(AG.docs, 'docs', null)]

// ── the window: one tab ──
const SET = { type: 'settings', tab: 'pc_connection' }, TREE = { type: 'agent_list' }
const VIEW = 'v1'
const layout = q.get('layout') ?? 'settings'
const slot = (id, content) => ({ type: 'slot', id, content })
const SPLIT = 0.3
const root = layout === 'settings' ? slot('s1', SET) : layout === 'tree' ? slot('s1', TREE) : { type: 'split', id: 'd1', dir: 'left_right', ratio: SPLIT, a: slot('s1', TREE), b: slot('s2', SET) }
const two = root.type === 'split'
const nb = (left, right) => ({ up: null, down: null, left, right })
const snapshot = { view_id: VIEW, layout: root, focused_slot_id: two ? 's2' : 's1', expanded: false, foreign_slots: [],
  slot_spatial: two ? [{ slot_id: 's1', neighbors: nb(null, 's2'), ordinal: 0 }, { slot_id: 's2', neighbors: nb('s1', null), ordinal: 1 }] : [{ slot_id: 's1', neighbors: nb(null, null), ordinal: 0 }],
  slot_rects: two ? [{ slot_id: 's1', x0: 0, y0: 0, x1: SPLIT, y1: 1 }, { slot_id: 's2', x0: SPLIT, y0: 0, x1: 1, y1: 1 }] : [{ slot_id: 's1', x0: 0, y0: 0, x1: 1, y1: 1 }],
  split_rects: two ? [{ split_id: 'd1', dir: 'left_right', x0: 0, y0: 0, x1: 1, y1: 1, at: SPLIT }] : [], ratio_min: 0.1, ratio_max: 0.9,
  slot_generations: two ? [{ slot_id: 's1', generation: 0 }, { slot_id: 's2', generation: 0 }] : [{ slot_id: 's1', generation: 0 }], version: 1 }
const tabs = { label: 'main', window_id: 'main', number: 1, title: 'Engram', tabs: [{ id: VIEW, name: layout === 'tree' ? '에이전트 트리' : '설정', named: false, expanded: false }], active: VIEW, version: 1 }

// ── Tauri ──
const cbs = new Map(), listeners = new Map()
let n = 0
const emit = (event, payload) => { for (const [eid, l] of listeners) if (l.event === event) cbs.get(l.handler)?.({ event, id: eid, payload }) }
const unhandled = []
const push = next => { peer = next; emit('peer-state-updated', peer) }
const reply = (request_id, outcome) => ({ CommandReply: { reply: { request_id, outcome }, socket_epoch: 1 } })
function bus({ name, request_id, args }) {
  if (name === 'peer.list') return reply(request_id, { Ok: peer })
  if (name === 'peer.add') {
    push({ ...peer, pcs: [...peer.pcs, { ...pc('studio'), id: args.id, name: args.name, address: args.address ?? null }] })
    return reply(request_id, { Ok: { outcome: 'applied', request: null, message: 'applied', entry: '1' } })
  }
  if (name === 'peer.setNetwork') return reply(request_id, { Err: { code: 'BLOCKED', message: 'trusted list was changed outside Engram' } })
  if (name === 'agent.rosterSummary') return reply(request_id, { Ok: { agents: profiles.map(p => ({ agent_id: p.id, name: p.display_name, harness: 'claude', mode: 'StreamJson', takes_presets: true, severity: 'none', reasons: [], skipped: [], omissions: [], last_refusal: [] })) } })
  unhandled.push('bus ' + name)
  return reply(request_id, { Err: { code: 'NOT_FOUND', message: 'shots: ' + name } })
}
const COMMANDS = {
  // A dialog that came by itself starts its first second only while the window can be seen.
  'plugin:window|is_visible': () => true, 'plugin:window|is_minimized': () => false,
  'plugin:app|identifier': () => 'com.engram.dashboard',
  get_usage_snapshot: () => { throw 'shots: no usage' },
  'plugin:event|listen': a => { const id = ++n; listeners.set(id, { event: a.event, handler: a.handler }); return id },
  'plugin:event|unlisten': a => void listeners.delete(a.eventId),
  daemon_connection_state: () => ({ state: 'connected', band: null, cause: null }),
  forward_daemon_command: ({ cmd }) => {
    if (cmd.Command) return bus(cmd.Command.envelope)
    if (cmd.ListAgents) return { AgentList: { request_id: cmd.ListAgents.request_id, agents } }
    if (cmd.ListProfiles) return { ProfileList: { request_id: cmd.ListProfiles.request_id, profiles } }
    unhandled.push('cmd ' + Object.keys(cmd))
    return null
  },
  list_tabs: () => tabs, list_windows: () => ['main'], get_view: () => snapshot,
  window_role: () => ({ role: 'model', generation: null }),
  window_frame: () => ({ restored: { w: innerWidth, h: innerHeight }, maximized: false, fullscreen: false, insets: { t: 0, r: 8, b: 8, l: 8 }, focused: true, caption: { buttons: true, leading_inset: 0, snap_overlay: false }, zoom: 1 }),
  get_ui_settings: () => ({ theme: 'dark' }),
  settings_get: () => ({ rev: 0, items: [{ key: 'ui.language', value: 'ko', is_default: false }, { key: 'theme.default', value: 'dark', is_default: true }] }),
  keybindings_get: () => ({ rev: 0, file: 'missing', bindings: [] }),
  restore_status: () => ({ crash_copy: 'none', saved_at_ms: null, windows: null, tabs: null, durable: null, saves: true, state_file: 'ok' }),
  peer_state_cached: () => peer, peer_agents_cached: () => agentsOf,
}
window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener: (_e, id) => listeners.delete(id) }
window.__TAURI_INTERNALS__ = {
  metadata: { currentWindow: { label: 'main' }, currentWebview: { windowLabel: 'main', label: 'main' } }, plugins: {},
  transformCallback: (cb, once) => { const id = ++n; cbs.set(id, d => { if (once) cbs.delete(id); return cb?.(d) }); return id },
  unregisterCallback: id => cbs.delete(id), runCallback: (id, d) => cbs.get(id)?.(d), callbacks: cbs, convertFileSrc: p => p,
  invoke: async (cmd, args) => { const f = COMMANDS[cmd]; if (f) return f(args ?? {}); if (!unhandled.includes(cmd)) unhandled.push(cmd); return null },
}
window.__shots = { unhandled, push, ID, group, get peer() { return peer } }
