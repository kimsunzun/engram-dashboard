// node run.mjs [--label before] [--sizes 0,20,100,300] [--runs 3] [--phases type,stream,profile,nodes] [--out raw.json]
// One headless Edge, one page at a time. Serves dist-<label>/ on PAGE_PORT, drives Edge over CDP on CDP_PORT, deletes the profile at the end.
import { spawn } from 'node:child_process'
import { SourceMap } from 'node:module'
import { fileURLToPath } from 'node:url'
import http from 'node:http'
import path from 'node:path'
import fs from 'node:fs'
import os from 'node:os'

const HERE = path.dirname(fileURLToPath(import.meta.url))
const arg = (k, d) => { const i = process.argv.indexOf('--' + k); return i < 0 ? d : process.argv[i + 1] }
const label = arg('label', 'before')
const sizes = arg('sizes', '0,20,100,300').split(',').map(Number)
const streamSizes = arg('stream-sizes', '0,100,300').split(',').map(Number)
const runs = Number(arg('runs', '3'))
const phases = arg('phases', 'type,stream,profile,nodes').split(',')
const outFile = path.join(HERE, arg('out', label + '.json'))
const CDP_PORT = Number(process.env.CDP_PORT ?? 9337), PAGE_PORT = Number(process.env.PAGE_PORT ?? 4337)
const EDGE = 'C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe'
const TEXT = 'please check the reload path once more and tell me what is lo' // 60 keys used
const KEYS = [...TEXT].slice(0, 60)
const INTERVAL = 150
const sleep = (ms) => new Promise((r) => setTimeout(r, ms))
const now = () => performance.now()
const q = (a, p) => { if (!a.length) return null; const s = [...a].sort((x, y) => x - y); return s[Math.min(s.length - 1, Math.ceil(p * s.length) - 1)] }
const r1 = (x) => x == null ? null : Math.round(x * 10) / 10
const stat = (a) => ({ n: a.length, median: r1(q(a, 0.5)), p95: r1(q(a, 0.95)), max: r1(q(a, 1)), mean: r1(a.reduce((x, y) => x + y, 0) / a.length) })
/** Fixed piece of arithmetic in this process: tells a slowed machine from a slow page. */
const calibrate = () => { const t = now(); let x = 1; for (let i = 0; i < 4e7; i++) x = (x * 1103515245 + 12345) & 0x7fffffff; return r1(now() - t + (x === -1 ? 1 : 0)) }
const cpuTimes = () => os.cpus().reduce((a, c) => { const t = c.times; return { idle: a.idle + t.idle, all: a.all + t.user + t.nice + t.sys + t.irq + t.idle } }, { idle: 0, all: 0 })
const busyPercent = (a, b) => r1(100 * (1 - (b.idle - a.idle) / (b.all - a.all)))
const log = (...a) => console.log(new Date().toISOString().slice(11, 19), ...a)

// ---- static server ----
const TYPES = { '.html': 'text/html', '.js': 'text/javascript', '.css': 'text/css', '.woff2': 'font/woff2' }
const server = http.createServer((req, res) => {
  const u = new URL(req.url, 'http://x'), names = u.pathname.startsWith('/names/')
  const root = path.join(HERE, 'dist-' + label)
  // The profile page loads the unminified script; everything else is the same.
  if (u.pathname === '/app.js' && /names=1/.test(req.headers.referer ?? '')) return send(path.join(root + '-names', 'app.js'))
  return send(path.join(root, u.pathname === '/' ? 'index.html' : path.normalize(u.pathname)))
  function send(f) {
    fs.readFile(f, (e, b) => { if (e) { res.writeHead(404); res.end(); return } res.writeHead(200, { 'content-type': TYPES[path.extname(f)] ?? 'application/octet-stream', 'cache-control': 'no-store' }); res.end(b) })
  }
})
await new Promise((ok, no) => server.once('error', no).listen(PAGE_PORT, '127.0.0.1', ok))

// ---- Edge ----
const profileDir = path.join(HERE, 'edge-profile-' + process.pid)
const edge = spawn(EDGE, ['--headless=new', '--remote-debugging-port=' + CDP_PORT, '--user-data-dir=' + profileDir, '--no-first-run', '--no-default-browser-check',
  '--disable-extensions', '--disable-sync', '--disable-background-networking', '--disable-component-update', '--window-size=900,900', 'about:blank'], { stdio: 'ignore' })
log('edge pid', edge.pid)
let list
for (let i = 0; i < 100; i++) { try { list = await (await fetch('http://127.0.0.1:' + CDP_PORT + '/json/list')).json(); if (list.some((t) => t.type === 'page')) break } catch {} await sleep(100) }
const version = await (await fetch('http://127.0.0.1:' + CDP_PORT + '/json/version')).json()

const connect = (url) => new Promise((resolve, reject) => {
  const ws = new WebSocket(url), pending = new Map(), handlers = []
  let id = 0
  ws.onerror = () => reject(new Error('ws error'))
  ws.onmessage = (ev) => {
    const m = JSON.parse(ev.data)
    if (m.id) { const p = pending.get(m.id); pending.delete(m.id); m.error ? p.rej(new Error(JSON.stringify(m.error))) : p.res(m.result) } else for (const h of handlers) h(m)
  }
  ws.onopen = () => resolve({
    send: (method, params = {}) => new Promise((res, rej) => { pending.set(++id, { res, rej }); ws.send(JSON.stringify({ id, method, params })) }),
    on: (h) => handlers.push(h),
  })
})
const browser = await connect(version.webSocketDebuggerUrl)
const c = await connect(list.find((t) => t.type === 'page').webSocketDebuggerUrl)
const result = { label, startedAt: new Date().toISOString(), keys: KEYS.length, intervalMs: INTERVAL, machine: { cpu: os.cpus()[0].model, logicalCpus: os.cpus().length, ramGB: Math.round(os.totalmem() / 2 ** 30), os: os.release() }, browser: version.Browser, typing: [], streaming: [] }

let waiter = null
const pageErrors = result.pageErrors = []
c.on((m) => {
  if (m.method === 'Runtime.bindingCalled' && m.params.name === 'rigNotify') { const w = waiter; waiter = null; w?.(JSON.parse(m.params.payload)) }
  if (m.method === 'Runtime.exceptionThrown') pageErrors.push(m.params.exceptionDetails.exception?.description ?? m.params.exceptionDetails.text)
  if (m.method === 'Runtime.consoleAPICalled' && /error|warning/.test(m.params.type)) pageErrors.push(m.params.args.map((a) => a.value ?? a.description).join(' '))
})
const js = async (expression) => {
  const r = await c.send('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true })
  if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description ?? r.exceptionDetails.text)
  return r.result.value
}
const metrics = async () => { const { metrics: m } = await c.send('Performance.getMetrics'); return Object.fromEntries(m.map((x) => [x.name, x.value])) }
const delta = (a, b) => ({ task: (b.TaskDuration - a.TaskDuration) * 1e3, script: (b.ScriptDuration - a.ScriptDuration) * 1e3, layout: (b.LayoutDuration - a.LayoutDuration) * 1e3, style: (b.RecalcStyleDuration - a.RecalcStyleDuration) * 1e3 })
const waitIdle = async () => { for (let ok = 0, i = 0; ok < 2 && i < 120; i++) { const a = await metrics(); await sleep(400); ok = delta(a, await metrics()).task < 15 ? ok + 1 : 0 } }

async function open(turns, names = false) {
  await c.send('Page.navigate', { url: 'http://127.0.0.1:' + PAGE_PORT + '/?turns=' + turns + (names ? '&names=1' : '') })
  for (let i = 0; i < 600; i++) { if (await js('!!window.__rigDelivered && !!document.querySelector("textarea") && !document.querySelector("textarea").disabled').catch(() => false)) break; await sleep(100) }
  await waitIdle()
  const p = await js('__rig.textareaCenter()')
  for (const type of ['mousePressed', 'mouseReleased']) await c.send('Input.dispatchMouseEvent', { type, ...p, button: 'left', clickCount: 1 })
  if (await js('document.activeElement.tagName') !== 'TEXTAREA') throw new Error('textarea not focused')
  await waitIdle()
}
const keyArgs = (ch) => { const up = ch.toUpperCase(); return { key: ch, code: ch === ' ' ? 'Space' : 'Key' + up, windowsVirtualKeyCode: up.charCodeAt(0) } }
async function typeKeys(keys) {
  await js('__rig.reset()')
  const perKey = []
  const first = await metrics()
  let prev = first
  for (const ch of keys) {
    const painted = new Promise((r) => { waiter = r })
    const t = now()
    c.send('Input.dispatchKeyEvent', { type: 'keyDown', text: ch, unmodifiedText: ch, ...keyArgs(ch) })
    await painted
    await c.send('Input.dispatchKeyEvent', { type: 'keyUp', ...keyArgs(ch) })
    await sleep(Math.max(0, INTERVAL - (now() - t)))
    const m = await metrics()
    perKey.push(delta(prev, m)); prev = m
  }
  const value = await js('document.querySelector("textarea").value')
  if (value !== keys.join('')) throw new Error('typed text differs: ' + value)
  await sleep(300)
  const rec = await js('__rig.rec')
  const keydownEvents = rec.keys.map((k) => rec.events.find((e) => e.name === 'keydown' && Math.abs(e.startTime - k.keyTs) < 0.2)?.duration ?? null)
  return { paint: rec.keys.map((k) => k.paintedAt - k.keyTs), eventTiming: keydownEvents, perKey, longtasks: rec.longtasks, total: delta(first, prev) }
}

try {
  await c.send('Page.enable'); await c.send('Runtime.enable'); await c.send('Performance.enable')
  await c.send('Runtime.addBinding', { name: 'rigNotify' })
  await c.send('Emulation.setDeviceMetricsOverride', { width: 900, height: 900, deviceScaleFactor: 1, mobile: false })
  await c.send('Emulation.setFocusEmulationEnabled', { enabled: true })
  try { const g = await browser.send('SystemInfo.getInfo'); result.gpu = { devices: g.gpu.devices.map((d) => d.deviceString), compositing: g.gpu.featureStatus?.gpu_compositing, rasterization: g.gpu.featureStatus?.rasterization } } catch (e) { result.gpu = String(e) }

  if (phases.includes('type')) for (let run = 1; run <= runs; run++) for (const turns of sizes) {
    await open(turns)
    const info = await js('__rig.info()')
    const raf = await js('__rig.rafIntervals(60)')
    const a = await metrics(); await sleep(3000); const idleMs = delta(a, await metrics()).task
    const cal = [calibrate()], cpuA = cpuTimes()
    const t = await typeKeys(KEYS)
    const machineBusyPercent = busyPercent(cpuA, cpuTimes()); cal.push(calibrate())
    const row = { turns, run, machineBusyPercent, calibrationMs: cal, info, rafMedianMs: r1(q(raf, 0.5)), idleTaskMsPer150ms: r1(idleMs / 20), paint: stat(t.paint), eventTiming: { ...stat(t.eventTiming.filter((x) => x != null)), below16ms: t.eventTiming.filter((x) => x == null).length },
      task: stat(t.perKey.map((k) => k.task)), script: stat(t.perKey.map((k) => k.script)), layout: stat(t.perKey.map((k) => k.layout)), style: stat(t.perKey.map((k) => k.style)), longtasks: { ...stat(t.longtasks.map((x) => x.duration)), over50: t.longtasks.length }, raw: t }
    result.typing.push(row)
    log('type', turns, 'run', run, 'paint', JSON.stringify(row.paint), 'task', JSON.stringify(row.task), 'event', JSON.stringify(row.eventTiming), 'machine busy %', machineBusyPercent, 'calibration', cal.join('/'))
  }

  if (phases.includes('stream')) for (let run = 1; run <= runs; run++) for (const turns of streamSizes) {
    await open(turns)
    await js('__rig.openTurn()'); await waitIdle(); await js('__rig.reset()')
    let a = await metrics()
    const s = await js('__rig.streamAtCadence(100, 30)')
    const cad = delta(a, await metrics())
    await open(turns)
    await js('__rig.openTurn()'); await waitIdle(); await js('__rig.reset()')
    const per = [], paint = []
    a = await metrics()
    for (let k = 0; k < 100; k++) {
      const t = now()
      paint.push(await js('__rig.feedOne(' + k + ', 100)'))
      await sleep(Math.max(0, 30 - (now() - t)))
      const b = await metrics(); per.push(delta(a, b)); a = b
    }
    await sleep(200)
    const lt = await js('__rig.rec.longtasks')
    const inWall = s.frames.filter((f) => f >= 0 && f <= s.wallMs), gaps = inWall.slice(1).map((f, i) => f - inWall[i])
    const row = { turns, run,
      cadence: { mainMsPerDelta: r1(cad.task / 100), scriptMsPerDelta: r1(cad.script / 100), layoutStyleMsPerDelta: r1((cad.layout + cad.style) / 100), wallMs: r1(s.wallMs), scheduledMs: s.scheduledMs, busyShare: r1(100 * cad.task / s.wallMs), lagMs: stat(s.lag), framesPainted: inWall.length, frameGapMs: stat(gaps), longtasks: s.longtasks.length, longtaskMs: stat(s.longtasks.map((x) => x.duration)) },
      single: { task: stat(per.map((k) => k.task)), script: stat(per.map((k) => k.script)), layoutStyle: stat(per.map((k) => k.layout + k.style)), feedToPaint: stat(paint), longtasks: lt.length, longtaskMs: stat(lt.map((x) => x.duration)) },
      raw: { cadence: s, cadenceTotals: cad, single: per, singlePaint: paint } }
    result.streaming.push(row)
    log('stream', turns, 'run', run, 'cadence', JSON.stringify({ ...row.cadence, lagMs: row.cadence.lagMs.max }), 'single', JSON.stringify(row.single.task))
  }

  if (phases.includes('nodes')) {
    await open(100)
    await js('__rig.snapshotNodes()')
    const idleCheck = (await sleep(1000), await js('__rig.compareNodes()'))
    await js('__rig.snapshotNodes()')
    await typeKeys(['a'])
    result.nodes = { control_noKey_1s: idleCheck, afterOneKey: await js('__rig.compareNodes()') }
    log('nodes', JSON.stringify(result.nodes))
  }

  if (phases.includes('profile')) {
    await open(100, true)
    await c.send('Profiler.enable'); await c.send('Profiler.setSamplingInterval', { interval: 250 })
    await c.send('Profiler.start')
    const t = await typeKeys(KEYS.slice(0, 20))
    const { profile } = await c.send('Profiler.stop')
    fs.writeFileSync(path.join(HERE, label + '.cpuprofile'), JSON.stringify(profile))
    result.profile = { keys: 20, perKeyMainMs: Object.fromEntries(Object.entries(t.total).map(([k, v]) => [k, r1(v / 20)])), paint: stat(t.paint), ...analyse(profile) }
    log('profile', JSON.stringify(result.profile, null, 1))
  }
} finally {
  result.finishedAt = new Date().toISOString()
  fs.writeFileSync(outFile, JSON.stringify(result))
  await Promise.race([browser.send('Browser.close').catch(() => {}), sleep(3000)])
  for (let i = 0; i < 50 && edge.exitCode === null; i++) await sleep(100)
  if (edge.exitCode === null) edge.kill()
  server.close(); server.closeAllConnections()
  for (let i = 0; i < 20; i++) { try { fs.rmSync(profileDir, { recursive: true, force: true }); break } catch { await sleep(500) } }
  log('done', outFile, 'edge exit', edge.exitCode, 'profile dir left', fs.existsSync(profileDir))
}
process.exit(0)

/** Self time by category. A sample belongs to the nearest frame, walking up from the leaf, that has a category — native DOM calls go to their caller. */
function analyse(profile) {
  const map = new SourceMap(JSON.parse(fs.readFileSync(path.join(HERE, 'dist-' + label + '-names', 'app.js.map'), 'utf8')))
  const nodes = new Map(profile.nodes.map((n) => [n.id, n])), parent = new Map()
  for (const n of profile.nodes) for (const ch of n.children ?? []) parent.set(ch, n.id)
  const src = (n) => { if (n.src === undefined) { const f = n.callFrame; n.src = /app\.js/.test(f.url) ? (map.findEntry(f.lineNumber, f.columnNumber)?.originalSource ?? '?') : '' } return n.src }
  const cat = (n) => {
    const s = src(n)
    if (!s) return null
    if (/node_modules\/katex|rehype-katex/.test(s)) return 'katex'
    if (/highlight\.js|lowlight|rehype-highlight/.test(s)) return 'highlight'
    if (/hast-util-to-jsx-runtime|style-to-|inline-style-parser/.test(s)) return 'markdown: tree to React elements'
    if (/micromark|mdast|hast|unist|unified|remark|rehype|react-markdown|vfile|property-information|markdown-table|decode-named|character-entities|html-void|space-separated|comma-separated|devlop|bail|trough|extend|ccount|longest-streak|zwitch|web-namespaces|escape-string|trim-lines|html-url|estree/.test(s)) return 'markdown: parse and transform'
    if (/react-dom|scheduler|node_modules\/react\//.test(s)) return 'React'
    if (/perf\/rig/.test(s)) return 'rig'
    if (/node_modules/.test(s)) return 'other packages'
    return 'app code (src/)'
  }
  const self = {}, files = {}, domNative = {}
  let total = 0, underMarkdown = 0
  const step = profile.timeDeltas
  profile.samples.forEach((id, i) => {
    const dt = (step[i + 1] ?? 0) / 1e3
    const leaf = nodes.get(id), name = leaf.callFrame.functionName
    let k = null
    if (['(idle)', '(program)', '(garbage collector)', '(root)'].includes(name)) k = name
    let markdown = false
    for (let p = id; p !== undefined; p = parent.get(p)) { const cc = cat(nodes.get(p)); if (k === null && cc) k = cc; if (cc === 'katex' || cc === 'highlight' || cc?.startsWith('markdown')) markdown = true }
    k ??= 'native, no script caller'
    self[k] = (self[k] ?? 0) + dt
    if (k === '(idle)') return
    total += dt
    if (markdown) underMarkdown += dt
    if (k === 'React') { const leafName = src(leaf) ? 'React script' : 'native DOM: ' + name; domNative[leafName] = (domNative[leafName] ?? 0) + dt }
    const s = src(leaf) || name
    const f = s.replace(/^.*node_modules\//, '').split('/').slice(0, s.includes('node_modules/@') ? 2 : 1).join('/')
    files[f] = (files[f] ?? 0) + dt
  })
  const share = (o) => Object.fromEntries(Object.entries(o).sort((a, b) => b[1] - a[1]).slice(0, 16).map(([k, v]) => [k, { ms: r1(v), percent: r1(100 * v / total) }]))
  return { nonIdleMs: r1(total), idleMs: r1(self['(idle)'] ?? 0), underMarkdownPercent: r1(100 * underMarkdown / total), byCategory: share(Object.fromEntries(Object.entries(self).filter(([k]) => k !== '(idle)'))), insideReact: share(domNative), topPackages: share(files) }
}
