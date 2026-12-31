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
const state = o => ({ state: 'ready', retrying: false, endpoint_reason: null, reason: null, id: ID.me, addresses: ['192.168.0.10:51377'], network: net(), name: 'my-pc', endpoint: 'up', endpoint_error: null, pcs: [], knocks: [], phone_access: false, phones: [], nearby: [], requests: [], actions: [], ...o })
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
    lines: blocks.filter(b => b !== '').join('\n\n').split('\n'), popup: true, title_text: title, changes, consequence, notes, details: det, compare_id, put_off: null, waits_for_ready: false, presentation: 1, takes_yes: true }
}
const askAdd = request({ id: '9c41e07ab52d', kind: 'add', summary: 'add PC "studio" (' + group(ID.studio) + ')',
  title: '「builder」 에이전트가 PC를 추가하려고 합니다',
  changes: [{ label: 'PC 이름', from: null, to: '"studio"' }, { label: '직접 주소', from: null, to: '없음' }],
  compare_id: group(ID.studio),
  consequence: '허용하면 PC 목록에 추가됩니다. 해당 PC가 현재 PC에 연결하고 현재 PC의 에이전트에게 메일을 보낼 수 있습니다. 해당 PC에 표시된 ID와 같은지 확인하세요.', details: [] })
const askRename = request({ id: '27f0b8d3e61c', kind: 'rename', summary: 'rename PC ' + group(ID.laptop) + ' to "studio"',
  title: '「builder」 에이전트가 「laptop」 PC의 이름을 바꾸려고 합니다',
  changes: [{ label: '', from: '"laptop"', to: '"studio"' }],
  consequence: '허용하면 메일 주소도 바뀝니다. 에이전트@laptop(으)로는 더 이상 메일을 보낼 수 없습니다.', details: [{ label: 'PC ID', value: group(ID.laptop) }] })
const asked = r => state({ pcs: [laptop(), office()], requests: [r], actions: ["1 request(s) from agents wait for a human's answer (the app or the dialog) — agents cannot answer them"] })

const sys = (kind, o) => ({ request: 'q41c07aa19ef', kind, summary: '', agent_id: null, agent_name: null, origin: null, asked_at_ms: NOW, expires_in_s: null, title: 'Engram', heading: o.title_text, lines: [], popup: false, compare_id: null, notes: [], details: [{ label: '요청 번호', value: 'q41c07aa19ef' }], put_off: null, waits_for_ready: false, presentation: 3, takes_yes: true, ...o })
const only = (label, to) => ({ label, from: null, to })
const askList = o => sys('acceptList', { title_text: 'PC 목록이 Engram 밖에서 바뀌었습니다',
  changes: [only('PC 목록', '3대'), ...['laptop', 'office', 'studio'].flatMap(n => [only('PC 이름', '"' + n + '"'), only('PC ID', group(ID[n])), only('직접 주소', '없음')]), only('다른 PC와 연결', '켜짐'), only('휴대폰 연결 허용', '꺼짐'), only('로컬 네트워크', '켜짐'), only('릴레이 서버', '켜짐'), only('외부 직접 연결', '꺼짐'), only('주소 조회 서버', '꺼짐')],
  consequence: '받아들이면 지금 목록 그대로 다른 PC와의 연결이 켜집니다. 받아들이기 전에는 다른 PC와의 연결이 꺼져 있습니다.', ...o })
const askAdopt = o => sys('adopt', { title_text: '예전 PC에서도 Engram을 계속 쓰나요?', changes: [only('기기 ID', '"8f1c2a77b0"'), only('휴대폰', '2대'), ...[['pixel', 'near'], ['tablet', 'knock']].flatMap(([n, id]) => [only('휴대폰', '"' + n + '" — Engram의 모든 기능을 쓸 수 있음'), only('휴대폰 ID', group(ID[id]))]), only('휴대폰 연결 허용', '켜짐')],
  consequence: '계속 쓴다면 「새 ID로 시작」을 고르세요: 현재 PC에 새 ID와 빈 PC 목록이 생기고 예전 ID는 그대로 남습니다. 연결할 PC를 여기에서 추가하고, 각 PC에서도 새 ID를 추가하세요. 더 쓰지 않는다면 「예전 ID 계속 쓰기」를 고르세요: 예전 ID와 PC 목록이 현재 PC의 것이 됩니다. 두 PC가 한 ID를 함께 쓰면 안 됩니다.', ...o })
const askAdoptDamaged = o => askAdopt({ title_text: '예전 ID의 PC 목록을 읽을 수 없습니다. 새 ID로 시작할까요?', takes_yes: false, changes: [only('기기 ID', '"8f1c2a77b0"')],
  notes: ['예전 ID와 함께 저장된 목록을 지금 읽을 수 없어 거기에 있는 휴대폰을 알 수 없고, 예전 ID를 계속 쓸 수도 없습니다. Engram이 목록 읽기를 계속 다시 시도합니다.'],
  consequence: '그러면 현재 PC에 새 ID와 빈 PC 목록이 생기고 예전 ID는 그대로 남습니다. 연결할 PC를 여기에서 추가하고, 각 PC에서도 새 ID를 추가하세요.', ...o })
const askKey = request({ id: '5ab07c19d2ee', kind: 'regenerateKey', summary: 'make a new ID key', title: '「builder」 에이전트가 새 ID 키를 만들려고 합니다', changes: [only('ID', '새로 만듦')], consequence: '허용하면 현재 PC의 ID가 바뀝니다. 다른 모든 PC에서 옛 ID를 지우고 새 ID를 추가해야 합니다.', details: [] })
const far = { pcs: ['laptop', 'office', 'studio'].map(n => pc(n, { last_connected_ms: NOW - 26 * HOUR })) }
const full = o => state({ endpoint: 'off', addresses: [], ...far, knocks: [{ kind: 'pc', id: ID.knock, name: null, count: 2, last_at_ms: NOW - 4 * MIN }], nearby: [], phones: [{ id: ID.near, name: 'pixel', connected: false, last_connected_ms: NOW - 5 * HOUR }], ...o })

const STATES = {
  'blk-list': () => full({ state: 'list_changed_outside', requests: [askList({ put_off: q.get('put') })] }),
  'blk-busy': () => full({ state: 'list_changed_outside' }),
  'blk-adopt': () => full({ state: 'adopt_or_fresh', id: null, pcs: [], phones: [], requests: [askAdopt({ put_off: 'run' })] }),
  'blk-adopt1': () => full({ state: 'adopt_or_fresh', retrying: true, id: null, pcs: [], phones: [], requests: [askAdoptDamaged({ put_off: 'run' })] }),
  'blk-key': () => full({ state: 'key_unreadable', id: null }),
  'blk-transient': () => full({ state: 'key_transient', retrying: true, id: null }),
  'blk-newer': () => full({ state: 'list_refused' }),
  'pop-list': () => full({ state: 'list_changed_outside', requests: [askList({ popup: true })] }),
  'pop-adopt': () => full({ state: 'adopt_or_fresh', id: null, pcs: [], phones: [], requests: [askAdopt({ popup: true })] }),
  'pop-key': () => state({ pcs: [laptop()], requests: [askKey] }),
  'err-server': () => state({ pcs: [laptop()], endpoint: 'error', endpoint_error: 'relay url', endpoint_reason: { reason: 'bad_server', field: 'relay' }, phone_access: true, network: net({ relay: 'relay.example.com', direct: true, lookup_on: true }) }),
  'err-port': () => state({ pcs: [laptop()], endpoint: 'error', endpoint_error: 'bind', endpoint_reason: { reason: 'port_in_use', port: 47120 }, network: net({ direct: true, lookup_on: true }) }),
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
// The daemon gone and back, as the shell tells every window; while it is gone the last state pushed is all the page has.
const connection = up => emit('daemon-connection-state', { state: up ? 'connected' : 'down', band: up ? null : { kind: 'not_connected', refused: false }, cause: null })
const reply = (request_id, outcome) => ({ CommandReply: { reply: { request_id, outcome }, socket_epoch: 1 } })
function bus({ name, request_id, args }) {
  if (name === 'peer.list' && q.get('stale')) return reply(request_id, { Err: { code: 'INTERNAL', message: 'no answer', args: null } })
  if (name === 'peer.list') return reply(request_id, { Ok: peer })
  if (name === 'peer.add') {
    push({ ...peer, pcs: [...peer.pcs, { ...pc('studio'), id: args.id, name: args.name, address: args.address ?? null }] })
    return reply(request_id, { Ok: { outcome: 'applied', request: null, message: 'applied', entry: '1' } })
  }
  const refuse = (code, reason) => reply(request_id, { Err: { code, message: 'the daemon says no', args: reason } })
  if (name === 'peer.setNetwork') { const f = ['port', 'address_lookup', 'relay'].find(k => k in args); return refuse('INVALID_ARGUMENT', { reason: 'bad_value', field: f }) }
  if (name === 'peer.edit' && args.address) return refuse('INVALID_ARGUMENT', { reason: 'bad_value', field: 'address' })
  if (name === 'peer.edit') return refuse('INVALID_ARGUMENT', { reason: 'name_taken', kind: 'pc' })
  if (name === 'peer.approve' && q.get('late')) return reply(request_id, { Err: { code: 'TIMEOUT', message: 'no answer in time' } })
  if (name === 'peer.approve' && q.get('fail')) return reply(request_id, { Err: { code: 'INTERNAL', message: 'peers.json could not be written', args: { reason: 'applied_failed' } } })
  if (name === 'peer.approve') return reply(request_id, { Ok: { outcome: 'applied', id: ID.studio, id_change: 'new_key', moved: [] } })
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
  get_ui_settings: () => ({ theme: q.get('theme') ?? 'dark' }),
  settings_get: () => ({ rev: 0, items: [{ key: 'ui.language', value: q.get('lang') ?? 'ko', is_default: false }, { key: 'theme.default', value: q.get('theme') ?? 'dark', is_default: true }] }),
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
// The texts that change by themselves on the PC connection page, on one page with three PCs and a phone ("node shoot.mjs heights"). The page keeps its height
//   through all of them (ui-rules R56) but the last group, which adds the line that says a block; `ENTRIES` is what it lists besides, each measured apart.
const base = o => state({ pcs: [laptop(), office(), studio()], phones: [{ id: ID.near, name: 'pixel', connected: true, last_connected_ms: NOW - 5 * HOUR }], ...o })
const DUPLICATE = "suspected duplicate identity — this PC's link to it keeps being replaced"
const manyIds = n => Array.from({ length: n }, (_, i) => String(i + 1).repeat(64))
const nearBy = (n, name) => manyIds(n).map((id, i) => ({ id, name: name && i % 2 === 0 ? 'near-' + i : null, addresses: ['192.168.0.' + (30 + i) + ':50962'], last_seen_ms: NOW }))
const asking = (n, kind) => manyIds(n).map((id, i) => ({ kind, id, name: kind === 'pc' && i % 2 === 1 ? 'asks-' + i : null, count: 1, last_at_ms: NOW - 4 * MIN }))
const failed = (reason, o) => base({ endpoint: 'error', endpoint_error: 'the endpoint could not bind: ' + 'a long cause from outside '.repeat(6), endpoint_reason: reason, ...o })
const switchedOff = { endpoint: 'off', addresses: [], pcs: [laptop, office, studio].map(p => p({ online: 'offline' })) }
const HEIGHTS = {
  'all linked': () => base({ pcs: [laptop(), office({ online: 'online' }), studio({ online: 'online' })] }),
  'as listed': () => base(),
  'all dropped': () => base({ pcs: [laptop, office, studio].map(p => p({ online: 'offline', last_connected_ms: NOW - 3 * HOUR })), phones: [{ id: ID.near, name: 'pixel', connected: false, last_connected_ms: NOW - 5 * HOUR }] }),
  'waiting for the others': () => base({ pcs: [laptop, office, studio].map(p => p({ online: 'refused' })) }),
  'two copies': () => base({ pcs: [laptop({ online: 'duplicate_identity', warning: DUPLICATE }), office({ warning: DUPLICATE }), studio()] }),
  'words that hardly ever show': () => base({ pcs: [laptop({ online: 'version_mismatch' }), office({ online: 'endpoint_error' }), studio({ online: 'refused', warning: DUPLICATE })] }),
  'relay off': () => base({ network: net({ relay_on: false }), pcs: [laptop, office, studio].map(p => p({ online: 'offline' })) }),
  'every method off': () => base({ ...switchedOff, network: net({ lan: false, relay_on: false }) }),
  'endpoint off for a moment': () => base({ endpoint: 'off' }),
  'endpoint: no known cause': () => failed(null),
  'endpoint: relay address': () => failed({ reason: 'bad_server', field: 'relay' }),
  'endpoint: lookup address, phones on': () => failed({ reason: 'bad_server', field: 'address_lookup' }, { phone_access: true }),
  'endpoint: port': () => failed({ reason: 'port_in_use', port: 47120 }),
  'switch off': () => base({ ...switchedOff, network: net({ enabled: false }) }),
  'switch off, phones on': () => base({ network: net({ enabled: false }), phone_access: true, pcs: switchedOff.pcs }),
  'no ID yet': () => base({ state: 'no_identity', id: null }),
  'no name yet': () => base({ name: null }),
}
const BLOCKS = {
  'not started': () => base({ state: 'not_started', id: null, name: null, network: null, endpoint: 'off' }),
  'list changed outside': () => base({ ...switchedOff, state: 'list_changed_outside', requests: [askList()] }),
  'key not readable': () => base({ ...switchedOff, state: 'key_unreadable', id: null }),
  'key not readable now': () => base({ ...switchedOff, state: 'key_transient', retrying: true, id: null }),
}
const ENTRIES = {
  'nothing more': {},
  'two PCs and a phone ask': { knocks: [...asking(2, 'pc'), { ...asking(3, 'phone')[2] }] },
  'five nearby': { nearby: nearBy(5, true) },
  // The same entries twice, so the second is compared with the first: more addresses heard for each. The first address coming or going is no such pair:
  //   the PC enters or leaves PCs nearby at that moment. Nor does this see how long ago a PC asked or a phone was connected: those words grow by themselves and
  //   can take a second line in a narrow window.
  'two that ask, heard nearby': { knocks: asking(2, 'pc'), nearby: nearBy(2, true) },
  'the same, heard at more addresses': { knocks: asking(2, 'pc'), nearby: nearBy(2, true).map(n => ({ ...n, addresses: [...n.addresses, '[fe80::1c2d:3e4f:5a6b:7c8d]:50962', '10.0.0.7:50962'] })) },
}
window.__shots = { STATES, HEIGHTS, BLOCKS, ENTRIES, full, askList, unhandled, push, connection, ID, group, get peer() { return peer } }
