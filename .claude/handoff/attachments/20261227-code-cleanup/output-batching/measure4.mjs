// node measure.mjs <old|new> <round> — one launch of one build: warm-up print, two measured prints at the wide and at the narrow width, 60 keys.
import fs from 'node:fs'
import { spawnSync } from 'node:child_process'
const [variant, round, exploreOnly] = process.argv.slice(2)
const K = "C:/Users/kimsunzun/AppData/Local/Temp/claude/s/186394246258/scratchpad/coder84", W = "I:/Engram/apps/engram-dashboard-wt6", PORT = 9351
const dir = K + '/live/' + variant + '-' + round
const sleep = (ms) => new Promise((r) => setTimeout(r, ms))
const ps = (...args) => { const r = spawnSync('powershell', ['-NoProfile', '-ExecutionPolicy', 'Bypass', ...args], { encoding: 'utf8' }); return r.stdout + r.stderr }
const launch = (exe, log, env) => { const out = ps('-Command', "& '" + W + "/scripts/launch-detached.ps1' -Exe '" + exe + "' -LogFile '" + log + "' -EnvVars " + env.map((e) => "'" + e + "'").join(',')); const m = /PID=(\d+)/.exec(out); if (!m) throw new Error('launch failed: ' + out); return Number(m[1]) }
const kill = (pid) => spawnSync('taskkill', ['/PID', String(pid), '/T', '/F'], { encoding: 'utf8' }).stdout
let others = ps('-Command', "Get-Process -Name 'engram-dashboard*' -ErrorAction SilentlyContinue | Where-Object { $_.Path -notlike '*\\target\\debug\\*' } | ForEach-Object { $_.Id.ToString() + ' ' + $_.Path }").trim()
for (let i = 0; others && i < 90; i++) { await sleep(10000); others = ps('-Command', "Get-Process -Name 'engram-dashboard*' -ErrorAction SilentlyContinue | Where-Object { $_.Path -notlike '*\\target\\debug\\*' } | ForEach-Object { $_.Id.ToString() + ' ' + $_.Path }").trim() }
if (others) { console.log('ANOTHER_APP_RUNS ' + others); process.exit(3) }
fs.rmSync(dir, { recursive: true, force: true }); fs.mkdirSync(dir + '/data', { recursive: true })
const env = ['ENGRAM_DATA_DIR=' + dir + '/data', 'RUST_LOG=info']
const daemon = launch(K + '/' + variant + '/engram-dashboard-daemon.exe', dir + '/daemon.log', env)
let app = 0
const finish = (code) => { if (app) kill(app); kill(daemon); process.exit(code) }
try {
  await sleep(2500)
  app = launch(K + '/' + variant + '/engram-dashboard.exe', dir + '/app.log', [...env, 'WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=' + PORT, 'WEBVIEW2_USER_DATA_FOLDER=' + dir + '/webview'])
  // The main window is the page whose own Tauri label says so. A url cannot tell: the prewarmed spare window lists first and shows about:blank for its first 120 – 160 ms.
  const labelOf = (t) => new Promise((ok) => { const ws = new WebSocket(t.webSocketDebuggerUrl); ws.onerror = () => ok(null); ws.onopen = () => ws.send(JSON.stringify({ id: 1, method: 'Runtime.evaluate', params: { expression: 'window.__TAURI_INTERNALS__?.metadata?.currentWindow?.label ?? null', returnByValue: true } })); ws.onmessage = (e) => { const r = JSON.parse(e.data); if (r.id === 1) { ws.close(); ok(r.result?.result?.value ?? null) } } })
  let target
  for (let i = 0; i < 120 && !target; i++) { await sleep(500); try { for (const t of (await (await fetch('http://127.0.0.1:' + PORT + '/json/list')).json()).filter((t) => t.type === 'page')) if (await labelOf(t) === 'main') { target = t; break } } catch {} }
  if (!target) throw new Error('no page')
  const ws = new WebSocket(target.webSocketDebuggerUrl); await new Promise((ok, no) => { ws.onopen = ok; ws.onerror = () => no(new Error('ws')) })
  let id = 0; const waiting = new Map()
  ws.onmessage = (e) => { const m = JSON.parse(e.data); if (m.id) { const [r, j] = waiting.get(m.id); waiting.delete(m.id); m.error ? j(new Error(JSON.stringify(m.error))) : r(m.result) } }
  const send = (method, params) => new Promise((r, j) => { waiting.set(++id, [r, j]); ws.send(JSON.stringify({ id, method, params })) })
  const js = async (expression) => { const r = await send('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true, userGesture: true }); if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description ?? r.exceptionDetails.text); return r.result.value }
  for (let i = 0; i < 60; i++) { if (await js('!!(window.__ENGRAM_AGENT__ && window.__engramCmd && window.__TAURI__)')) break; await sleep(500) }
  await sleep(20000)
  await js(`window.__lib = (() => { const I = window.__TAURI__.core.invoke, run = window.__engramCmd.run, A = window.__ENGRAM_AGENT__
    const bus = (name, args) => I('forward_daemon_command', { cmd: { Command: { envelope: { name, request_id: crypto.randomUUID(), owner: '', proto_ver: 1, args } } } })
    const sl = (ms) => new Promise((r) => setTimeout(r, ms))
    return { I, run, A, bus, sl } })(); 1`)
  const made = await js("__lib.bus('agent.newProgram', { cwd: '" + K + "/live/work', name: null, program: 'cmd.exe', args: null }).then((r) => JSON.stringify(r))")
  await js('(async () => { for (const p of await __lib.A.listProfiles()) await __lib.A.spawnProfile(p.id, false) })()')
  await sleep(2500)
  const agents = await js('__lib.A.getAgents().then((l) => l.map((a) => ({ id: a.id, name: a.name, cols: a.cols })))')
  if (agents.length !== 1) throw new Error('agents: ' + JSON.stringify(agents) + ' ' + made)
  const agent = agents[0].id
  await js(`(async () => { const { I, run, sl } = __lib; const v = (await I('list_tabs', { window: 'main' })).active; const s = document.querySelector('[data-view-id="' + v + '"] [data-slot-id]'); window.__v = v; window.__s = s.dataset.slotId; await run('layout.setSlotContent', { viewId: v, slotId: window.__s, content: { type: 'agent', agent_id: '${agent}' } }); await sl(2500) })()`)
  const cols = async () => (await js('__lib.A.getAgents().then((l) => l[0].cols)'))
  // Counts what the output Channel hands the page; frames reads the new format, the old one is a frame per message.
  const hooked = await js(`(() => { const P = window.__p = { reset() { this.messages = 0; this.frames = 0; this.bytes = 0; this.sizes = []; this.last = 0; this.tail = []; this.key = null }, key: null }; P.reset()
    const seen = (raw) => { const now = performance.now(); P.messages++; P.bytes += raw.byteLength; P.last = now; P.sizes.push(raw.byteLength); const parts = []
      if (${variant === 'new'}) { const v = new DataView(raw); let at = 0; while (at + 4 <= raw.byteLength) { const n = v.getUint32(at); parts.push(new Uint8Array(raw, at + 4, n)); at += 4 + n } } else parts.push(new Uint8Array(raw))
      P.frames += parts.length; P.tail.push(...parts); if (P.tail.length > 12) P.tail.splice(0, P.tail.length - 12)
      if (P.key !== null) for (const f of parts) if (f[0] === 0 && f.indexOf(P.key, 29) >= 0) { P.keyAt = now; P.key = null } }
    const cb = window.__TAURI_INTERNALS__.callbacks; let n = 0; for (const [id, fn] of [...cb]) { n++; cb.set(id, (d) => { if (d && d.message instanceof ArrayBuffer && 'index' in d) seen(d.message); return fn(d) }) } return n })()`)
  const write = (text) => js('__lib.A.writeStdin(' + JSON.stringify(agent) + ', new TextEncoder().encode(' + JSON.stringify(text) + '))')
  const cpu = () => JSON.parse(ps('-File', K + '/live/cpu.ps1', '-App', String(app), '-Daemon', String(daemon)))
  // A print ends when its last line came and nothing followed for 1.5 s; the idle run is 9 s.
  const period = async (text) => { await js('window.__p.reset()'); const a = cpu(); const t0 = Date.now(); if (text) await write(text)
    if (!text) await sleep(9000); else while (Date.now() - t0 < 120000) { await sleep(500); if (await js('(() => { const p = window.__p; return performance.now() - p.last > 1500 && /line 01999/.test(p.tail.map((f) => new TextDecoder().decode(f.subarray(29))).join("")) })()')) break }
    const ms = Date.now() - t0; const b = cpu(); const p = await js('(() => { const p = window.__p; const s = p.sizes.slice().sort((x, y) => x - y); return { messages: p.messages, frames: p.frames, bytes: p.bytes, median: s[s.length >> 1] ?? 0, tail: p.tail.map((f) => new TextDecoder().decode(f.subarray(29))).join("") } })()')
    const d = (k) => Math.round(b[k] - a[k]); const web = d('browser') + d('renderer') + d('gpu') + d('other')
    return { ...p, tail: undefined, lastLine: /line 01999/.test(p.tail), ms, appWeb: d('app') + web, app: d('app'), browser: d('browser'), renderer: d('renderer'), gpu: d('gpu'), webOther: d('other'), daemon: d('daemon'), console: d('console'), loadBefore: a.load, loadAfter: b.load } }
  const report = (name, r) => console.log(JSON.stringify({ variant, round, name, ...r }))
  if (exploreOnly) report('explore', { hooked, made: made.slice(0, 300), cols: await cols(), url: target.url, cpu: cpu(), slots: await js("[...document.querySelectorAll('[data-slot-id]')].map((e) => { const r = e.getBoundingClientRect(); return [e.dataset.slotId, r.x, r.y, r.width, r.height] })") })
  const width = async (name) => { const c = await cols(); await period('type out.txt\r'); await sleep(1000); report(name + ' idle', { cols: c, ...(await period(null)) }); for (let i = 1; i <= 2; i++) { report(name + ' print' + i, { cols: c, ...(await period('type out.txt\r')) }); await sleep(800) } }
  await width('wide')
  // Key to echo: one key at a time, the next after the echo and a pause in which the wait of the batch is long over.
  await write('rem '); await sleep(500)
  const keys = []; for (let i = 0; i < 60; i++) { const ch = 'abcdefghijklmnopqrstuvwxyz'[i % 26]; keys.push(await js('(async () => { const p = window.__p; p.keyAt = 0; p.key = ' + ch.charCodeAt(0) + '; const t = performance.now(); __lib.A.writeStdin(' + JSON.stringify(agent) + ', new TextEncoder().encode("' + ch + '")); for (let i = 0; i < 500 && !p.keyAt; i++) await __lib.sl(4); return p.keyAt ? p.keyAt - t : null })()')); await sleep(120) }
  const got = keys.filter((k) => k !== null).sort((a, b) => a - b); const q = (f) => Math.round(got[Math.min(got.length - 1, Math.floor(got.length * f))] * 100) / 100
  report('keys', { n: got.length, min: q(0), p25: q(0.25), median: q(0.5), p75: q(0.75), p90: q(0.9), max: q(0.9999), mean: Math.round((got.reduce((a, b) => a + b, 0) / got.length) * 100) / 100, all: got.map((k) => Math.round(k * 100) / 100) })
  await write(String.fromCharCode(27)); await sleep(300)
  await js("(async () => { const { run, sl } = __lib; await run('slot.split.leftRight', { viewId: window.__v, slotId: window.__s }); await sl(800) })()")
  if (exploreOnly) { report('split', await js("(async () => { const { I, A } = __lib; const view = await I('get_view', { view: window.__v }).catch((e) => 'E ' + JSON.stringify(e)); return { view: JSON.stringify(view).slice(0, 1500), cols: (await A.getAgents())[0].cols } })()")); if (exploreOnly !== 'ratio') finish(0) }
  // The narrow slot: the ratio that gives 40 columns.
  report('ratio', { r: await js(fs.readFileSync(K + '/live/narrow.js', 'utf8')) })
  await sleep(1500)
  await width('narrow')
  await js('__lib.run("agent.kill", { agentId: ' + JSON.stringify(agent) + ' }).then(() => 1, () => 0)'); await sleep(500)
  finish(0)
} catch (e) { console.log('ERROR ' + (e.stack ?? e)); finish(1) }
