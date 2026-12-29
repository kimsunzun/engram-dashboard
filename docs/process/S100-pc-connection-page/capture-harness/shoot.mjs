// Real app components with made-up states, in headless Edge. Never starts a daemon, never turns the PC link on. Copy this folder to a scratch folder first: it writes out/, .vite/ and edge-profile/ beside itself.
// node shoot.mjs [name ...]  — starts its own dev server and headless Edge, writes out/<name>.png, stops both. "serve" = the dev server only.
import { spawn, execFileSync } from 'node:child_process'
import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath, pathToFileURL } from 'node:url'

const HERE = dirname(fileURLToPath(import.meta.url)).replaceAll('\\', '/')
const REPO = 'I:/Engram/apps/engram-dashboard'
const PORT = 5391
const mod = p => import(pathToFileURL(REPO + '/node_modules/' + p).href)
const { createServer } = await mod('vite/dist/node/index.js')
const react = (await mod('@vitejs/plugin-react/dist/index.js')).default
const tailwind = (await mod('@tailwindcss/vite/dist/index.mjs')).default

const server = await createServer({
  configFile: false, root: HERE, cacheDir: HERE + '/.vite', clearScreen: false, logLevel: 'warn',
  // The app's config root is the repository, so Tailwind finds its classes there; here the source folder is named for it (in memory only).
  plugins: [{ name: 'app-classes', enforce: 'pre', transform: (code, id) => (/src\/index\.css$/.test(id.split('?')[0]) ? code.replace('@import "tailwindcss";', '@import "tailwindcss" source("' + REPO + '/src");') : undefined) }, react(), tailwind(),
    // plugin-react asks for react from the root folder, which is the scratch folder: let each file find it from its own place.
    { name: 'react-of-the-app', enforce: 'post', configResolved: c => { for (const o of [c, ...Object.values(c.environments)]) { if (o.resolve?.dedupe) o.resolve.dedupe.length = 0; if (o.optimizeDeps?.include) o.optimizeDeps.include.length = 0 } } }],
  resolve: { alias: { '@': REPO + '/src' } },
  optimizeDeps: { entries: [REPO + '/src/main.tsx'] },
  server: { host: '127.0.0.1', port: PORT, strictPort: true, hmr: false, fs: { allow: [HERE, REPO] }, watch: null },
})
await server.listen()
if (process.argv[2] === 'serve') { console.log('http://127.0.0.1:' + PORT + '/?s=on-list'); await new Promise(() => {}) }

const EDGE = 'C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe'
const profile = HERE + '/edge-profile'
rmSync(profile, { recursive: true, force: true })
mkdirSync(HERE + '/out', { recursive: true })
const edge = spawn(EDGE, ['--headless=new', '--user-data-dir=' + profile, '--remote-debugging-port=0', '--no-first-run', '--no-default-browser-check', '--disable-background-networking', '--disable-sync', '--disable-extensions', '--disable-component-update', '--force-device-scale-factor=1', '--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1', 'about:blank'], { stdio: 'ignore' })
console.log('edge pid', edge.pid)
const wait = ms => new Promise(r => setTimeout(r, ms))
let ws
let seq = 0
const waiting = new Map(), logs = []
const send = (method, params = {}, sessionId) => new Promise((res, rej) => { const id = ++seq; waiting.set(id, { res, rej }); ws.send(JSON.stringify({ id, method, params, sessionId })) })
let session
const page = (m, p) => send(m, p, session)
const js = async expression => { const r = await page('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true }); if (r.exceptionDetails) throw new Error(expression.slice(0, 90) + ' → ' + (r.exceptionDetails.exception?.description ?? r.exceptionDetails.text)); return r.result.value }
const until = async (cond, ms = 20000) => { const end = Date.now() + ms; while (!(await js('!!(' + cond + ')'))) { if (Date.now() > end) throw new Error('timeout: ' + cond); await wait(100) } }
const T = id => "document.querySelector('[data-testid=\"" + id + "\"]')"
const size = (w, h) => page('Emulation.setDeviceMetricsOverride', { width: w, height: h, deviceScaleFactor: 1, mobile: false })
const click = async sel => {
  await until(sel)
  const p = await js('(() => { const e = ' + sel + '; e.scrollIntoView({ block: "nearest" }); const r = e.getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2] })()')
  for (const type of ['mousePressed', 'mouseReleased']) await page('Input.dispatchMouseEvent', { type, x: p[0], y: p[1], button: 'left', clickCount: 1 })
  await wait(150)
}
const type = async (id, text) => { await click(T(id)); await page('Input.insertText', { text }); await wait(80) }
const away = () => page('Input.dispatchMouseEvent', { type: 'mouseMoved', x: 1, y: 1 })
const blur = () => js('document.activeElement && document.activeElement.blur()')
const open = async (s, w, h, layout = 'settings') => {
  await size(w, h)
  logs.length = 0
  await page('Page.navigate', { url: 'http://127.0.0.1:' + PORT + '/?s=' + s + '&layout=' + layout })
  await until(layout === 'tree' ? "document.querySelector('[data-pc-row]')" : T('pc-methods'), 60000)
  await js('document.fonts.ready.then(() => 1)')
  await wait(500)
}
/** The window as tall as the settings page needs. */
const PANEL = T('settings-panel')
const fit = async w => { const h = await js('innerHeight - ' + PANEL + '.clientHeight + ' + PANEL + '.scrollHeight'); await size(w, h); await wait(300); const left = await js(PANEL + '.scrollHeight - ' + PANEL + '.clientHeight'); if (left > 0) throw new Error('still scrolls by ' + left); return h }
const FACTS = '(() => { const out = { size: [innerWidth, innerHeight], unhandled: __shots.unhandled, dialog: null, scrollers: [] };'
  + ' const d = document.querySelector("[role=dialog],[role=alertdialog]"); if (d) { const r = d.getBoundingClientRect(); out.dialog = [r.left, r.top, r.right, r.bottom].map(Math.round) }'
  + ' for (const e of document.querySelectorAll("*")) { const o = getComputedStyle(e).overflowY; if ((o === "auto" || o === "scroll") && e.scrollHeight > e.clientHeight) out.scrollers.push((e.dataset.testid || e.className || e.tagName) + " " + e.clientHeight + "/" + e.scrollHeight + (d && d.contains(e) ? " IN DIALOG" : "")) }'
  + ' out.keys = (document.body.innerText.match(/\\b(pcLink|peers|phones|settings|agent|ui|window)\\.[a-zA-Z]+/g) || []); out.text = d ? d.innerText : ""; return out })()'
const shot = async name => {
  await away(); await wait(250)
  // The first second of a dialog: its buttons are held and look dimmed.
  await until('!document.querySelector("[aria-modal=true] [data-held]")', 6000)
  const facts = await js(FACTS)
  const { data } = await page('Page.captureScreenshot', { format: 'png' })
  writeFileSync(HERE + '/out/' + name + '.png', Buffer.from(data, 'base64'))
  console.log(JSON.stringify({ name, ...facts, logs: [...new Set(logs)] }))
}
const menu = async (pcName, item) => {
  const row = '[...document.querySelectorAll("[data-pc]")].find(e => e.textContent.startsWith("' + pcName + '"))'
  await click(row + '?.querySelector("[data-testid=pc-more]")')
  await click('document.querySelector("[data-pc-menu-item=\\"' + item + '\\"]")')
}
const HOLD = 1300 // a dialog's first second is held (dimmed buttons)


const STYLE = "const st = document.createElement('style'); st.textContent = '[data-grey] .ui-settings-row > :first-child, [data-greyrow] > :first-child { opacity: .45 } [data-reason] { color: var(--text-muted); font-size: 13px; padding: 8px 4px 0 } .mk-bar { display: flex; gap: 12px; align-items: center; border: 1px solid var(--band-warning-border); background: var(--band-warning-bg); border-radius: 8px; padding: 12px 16px; font-size: 13px; line-height: 20px; margin-bottom: 4px } .mk-bar b { font-size: 14px; display: block } .mk-bar .ui-button { margin-left: auto; flex-shrink: 0 }'; document.head.append(st);"
const HELP = "const G = id => document.querySelector('[data-testid=\"' + id + '\"]'); const off = (g, skip) => { if (!g) return; g.dataset.grey = ''; g.querySelectorAll('button,input,[role=switch]').forEach(e => { if (!(skip && skip(e))) e.setAttribute('aria-disabled', 'true') }) }; const ICON = '<svg width=18 height=18 viewBox=\"0 0 24 24\" fill=none stroke=\"var(--status-blocked)\" stroke-width=2 style=\"flex-shrink:0\"><path d=\"m21.7 18-8-14a2 2 0 0 0-3.5 0l-8 14A2 2 0 0 0 4 21h16a2 2 0 0 0 1.7-3M12 9v4M12 17h.01\"/></svg>';"
const run = code => js('(() => {' + STYLE + HELP + code + ' return 1 })()')
const IDS = "[...document.querySelectorAll('[data-testid]')].map(e => e.dataset.testid + ':' + e.tagName + ':' + e.className).filter(x => /^(pc-|phone|settings)/.test(x)).join('\\n')"
const win = (name, w, h) => [name, async () => { await open('plain', w, h); await shot(name) }]
const APP_SHOTS = {
  'on-list': async () => { await open('on-list', 1000, 900); await fit(1000); await shot('on-list') },
  'on-methods': async () => {
    await open('on-methods', 1000, 900)
    const h = await js('innerHeight - ' + PANEL + '.clientHeight + ' + PANEL + '.scrollHeight - (' + T('pc-methods') + '.getBoundingClientRect().top - ' + PANEL + '.getBoundingClientRect().top + ' + PANEL + '.scrollTop) + 24')
    await size(1000, Math.ceil(h)); await wait(200)
    await js(PANEL + '.scrollTop = 1e6'); await shot('on-methods')
  },
  'on-empty': async () => { await open('on-empty', 1000, 900); await fit(1000); await shot('on-empty') },
  'link-off': async () => { await open('link-off', 1000, 900); await fit(1000); await shot('link-off') },
  'narrow-460': async () => { await open('on-list', 460, 900); await fit(460); await shot('narrow-460') },
  'add-pc-on': async () => {
    await open('add', 1000, 820); await click(T('pc-add')); await wait(HOLD)
    await type('pc-add-id', await js('__shots.ID.studio')); await type('pc-add-name', 'studio'); await type('pc-add-address', '203.0.113.24:47120'); await blur()
    await shot('add-pc-on')
  },
  'connecting': async () => {
    await open('add', 1000, 720); await click(T('pc-add')); await wait(HOLD)
    await type('pc-add-id', await js('__shots.ID.studio')); await type('pc-add-name', 'studio')
    await click(T('pc-add-submit')); await until(T('pc-add-connecting')); await wait(HOLD); await shot('connecting')
    await until(T('pc-add-no-response'), 40000); await wait(HOLD); await shot('no-response')
  },
  'edit-direct': async () => { await open('edit', 1000, 820); await menu('laptop', 'edit'); await until(T('pc-edit-name')); await wait(HOLD); await shot('edit-direct') },
  'edit-relay': async () => { await open('edit', 1000, 820); await menu('studio', 'edit'); await until(T('pc-edit-name')); await wait(HOLD); await shot('edit-relay') },
  'tree': async () => { await open('tree', 460, 420, 'tree'); await blur(); await shot('tree') },
  'approval-add': async () => { await open('approval-add', 1000, 720, 'both'); await until(T('peers-request-body')); await wait(HOLD); await shot('approval-add') },
  'approval-rename': async () => {
    await open('approval-rename', 1000, 720, 'both'); await until(T('peers-request-body')); await wait(HOLD); await shot('approval-rename')
    await click("document.querySelector('[aria-modal=true] [aria-expanded=false]')"); await until(T('peers-request-details')); await shot('approval-rename-open')
  },
}

const SHOTS = Object.fromEntries([
  ...Object.entries(APP_SHOTS),
  win('w-720', 720, 500), win('w-900', 900, 700), win('w-970', 970, 750), win('w-1100', 1100, 850),
  ['b-bar', async () => { await open('blocked', 1000, 900); await run("G('settings-pc-connection').insertAdjacentHTML('afterbegin', '<div class=mk-bar>' + ICON + '<div><b>지금은 PC 연결 설정을 바꿀 수 없습니다</b>신뢰 PC 목록이 Engram 밖에서 바뀌었습니다. 목록을 확인하고 받아들이면 다시 바꿀 수 있습니다.</div><button class=\"ui-press ui-button\">목록 확인…</button></div>'); G('pc-this').querySelector('.ui-settings-row').remove(); G('pc-turn-on-hint').remove(); ['pc-switch-section','pc-others','pc-nearby','phones','pc-methods'].forEach(i => off(G(i))); const n = G('pc-name'); n.setAttribute('aria-disabled','true'); n.closest('.ui-settings-row').dataset.greyrow = '';"); await fit(1000); await shot('b-bar') }],
  ['b-card', async () => { await open('blocked', 1000, 900); await run("const row = G('pc-switch-row'); const h0 = row.offsetHeight; const d = row.querySelector('.ui-settings-description').children; d[0].textContent = '지금은 PC 연결 설정을 바꿀 수 없습니다'; d[0].style.cssText = 'color:var(--text-primary, #fff);font-weight:600'; d[1].textContent = 'PC 목록이 Engram 밖에서 바뀌었습니다. 확인하고 받아들이면 다시 바꿀 수 있습니다.'; d[1].style.color = 'var(--text-primary, #ddd)'; const card = row.parentElement; card.style.background = 'var(--band-warning-bg)'; card.style.boxShadow = 'inset 0 0 0 1px var(--band-warning-border)'; row.insertAdjacentHTML('afterbegin', ICON); row.style.columnGap = '14px'; row.querySelector('.ui-settings-control').style.gap = '14px'; row.querySelector('.ui-settings-control').insertAdjacentHTML('afterbegin', '<button class=\"ui-press ui-button\">목록 확인…</button>'); G('pc-switch').setAttribute('aria-disabled', 'true'); G('pc-this').querySelector('.ui-settings-row').remove(); G('pc-turn-on-hint').remove(); ['pc-others','pc-nearby','phones','pc-methods'].forEach(i => off(G(i))); const n = G('pc-name'); n.setAttribute('aria-disabled','true'); n.closest('.ui-settings-row').dataset.greyrow = ''; window.__h = [h0, row.offsetHeight];"); console.log('row height before/after', JSON.stringify(await js('__h'))); await fit(1000); await shot('b-card') }],
  ['b-row', async () => { await open('blocked', 1000, 900); await run("G('pc-turn-on-hint').remove(); G('pc-this').querySelector('.ui-settings-row').querySelector('[role=alert]').insertAdjacentHTML('afterend', ' <button class=\"ui-press ui-button\" style=\"float:right\">목록 확인…</button>'); ['pc-switch-section','pc-others','pc-nearby','phones','pc-methods'].forEach(i => off(G(i))); const n = G('pc-name'); n.setAttribute('aria-disabled','true'); n.closest('.ui-settings-row').dataset.greyrow = ''; document.querySelectorAll('[data-grey] .ui-settings-control, [data-greyrow] .ui-settings-control').forEach(c => { c.style.display = 'flex'; c.style.gap = '10px'; c.style.alignItems = 'center'; c.insertAdjacentHTML('afterbegin', ICON) });"); await fit(1000); await shot('b-row') }],
  ...[['s-line', 1], ['s-quiet', 0], ['s-gnome', 2]].map(([name, mode]) => [name, async () => { await open('link-off', 1000, 900); await run("const mode = " + mode + "; const why = t => { const d = document.createElement('div'); d.dataset.reason = ''; d.textContent = t; return d }; G('pc-turn-on-hint').remove(); const o = G('pc-others'), n = G('pc-nearby'), m = G('pc-methods'); if (mode === 2) { [n, m].forEach(e => e.remove()); o.querySelector('.ui-settings-card').innerHTML = '<div class=ui-settings-row style=\"justify-content:center;text-align:center;padding:36px\"><div><div style=\"font-size:15px;font-weight:600\">다른 PC와의 연결이 꺼져 있습니다</div><div class=ui-settings-description>켜면 추가한 PC와 근처 PC, 연결 방법이 여기에 나옵니다.</div></div></div>'; G('pc-add').setAttribute('aria-disabled', 'true') } else { off(o, e => e.dataset.testid === 'pc-more'); off(n); off(m); m.querySelectorAll('.ui-settings-group > :not(.ui-settings-head):not(.ui-settings-card)').forEach(e => e.remove()); const card = n.querySelector('.ui-settings-card'); if (mode === 1) { o.append(why('「다른 PC와 연결」을 켜면 연결됩니다.')); [...card.querySelectorAll('*')].filter(e => !e.children.length).forEach(e => { e.textContent = '「다른 PC와 연결」을 켜면 근처 PC를 찾습니다.' }); m.append(why('「다른 PC와 연결」을 켜면 바꿀 수 있습니다.')) } }"); await fit(1000); await shot(name) }]),
  ['ids', async () => { await open('blocked', 1000, 900); console.log(await js(IDS)); console.log(await js("document.querySelector('[data-testid=pc-methods]').outerHTML.slice(0, 1500)")) }],
  ['b-now', async () => { await open('blocked', 1000, 900); await fit(1000); for (let i = 0; i < 4; i++) { await js("document.querySelectorAll('[data-testid=pc-methods] [role=switch]')[" + i + "].click()"); await wait(400) } await wait(600); await fit(1000); await shot('b-now') }],
])

let failed = 0
try {
  const portFile = join(profile, 'DevToolsActivePort')
  for (let i = 0; i < 150 && !existsSync(portFile); i++) await wait(100)
  await wait(200)
  const [port, path] = readFileSync(portFile, 'utf8').trim().split('\n')
  ws = new WebSocket('ws://127.0.0.1:' + port + path.trim())
  await new Promise((res, rej) => { ws.onopen = res; ws.onerror = rej })
  ws.onmessage = e => {
    const m = JSON.parse(e.data)
    if (m.id) { const w = waiting.get(m.id); waiting.delete(m.id); m.error ? w.rej(new Error(m.error.message)) : w.res(m.result) }
    else if (m.method === 'Runtime.consoleAPICalled' && ['error', 'warning'].includes(m.params.type)) logs.push(m.params.type + ': ' + m.params.args.map(a => a.value ?? a.description ?? '').join(' ').slice(0, 220))
    else if (m.method === 'Runtime.exceptionThrown') logs.push('exception: ' + (m.params.exceptionDetails.exception?.description ?? '').slice(0, 300))
  }
  const { targetInfos } = await send('Target.getTargets')
  const target = targetInfos.find(t => t.type === 'page')?.targetId ?? (await send('Target.createTarget', { url: 'about:blank' })).targetId
  session = (await send('Target.attachToTarget', { targetId: target, flatten: true })).sessionId
  await page('Page.enable'); await page('Runtime.enable')
  const names = process.argv.slice(2)
  for (const name of names.length ? names : Object.keys(SHOTS)) {
    try { await SHOTS[name]() } catch (e) { failed++; console.log('FAILED', name, e.message, JSON.stringify(logs.slice(0, 8))); try { await shot('_failed-' + name) } catch {} }
  }
  await send('Browser.close').catch(() => {})
} finally {
  await wait(800)
  if (edge.exitCode === null) try { execFileSync('taskkill', ['/PID', String(edge.pid), '/T', '/F'], { stdio: 'ignore' }) } catch {}
  await server.close()
}
process.exit(failed ? 1 : 0)
