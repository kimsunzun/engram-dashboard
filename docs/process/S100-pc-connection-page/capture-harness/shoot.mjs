// Real app components with made-up states, in headless Edge. Never starts a daemon, never turns the PC link on. Copy this folder to a scratch folder first: it writes out/, .vite/ and edge-profile/ beside itself.
// node shoot.mjs heights  — checks that a text which changes by itself leaves the PC connection page as long as it is (ADR-0592): the panel's scrollHeight in every
//   state of `HEIGHTS` and `BLOCKS` (`states.js`, a new state goes there) and while the daemon is not reached (ADR-0600), at 970 and 580 px, in English and Korean, with each list of `ENTRIES`. A state is
//   compared only with those that show the same entries. Prints each one that differs; exit 1 = one did.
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

/** The daemon is not reached any more, and the page has taken it in. */
const gone = async () => { await js('__shots.connection(false)'); await until(OFF('pc-new-key'), 5000); await wait(120) }
const back = async () => { await js('__shots.connection(true)'); await until('!(' + OFF('pc-new-key') + ')', 5000) }
const OFF = id => T(id) + '.getAttribute("aria-disabled") === "true"'

const heights = async () => {
  const HEIGHT = PANEL + '.scrollHeight'
  // Without the line of a block, which is the one exception, and the border between it and the next row; and without the lines under a list that a
  //   person's press brings (the switch or every method off), each with the 9 px above it.
  const REST = '(() => { const line = ' + T('pc-state-line') + '; const said = [' + T('pc-knocks-why') + ', ' + T('pc-others-why') + '].filter(Boolean); return ' + HEIGHT + ' - (line ? line.offsetHeight + 1 : 0) - said.reduce((sum, e) => sum + e.offsetHeight + 9, 0) })()'
  const ROWS = '(() => { const ids = a => [...document.querySelectorAll("[" + a + "]")].map(e => e.getAttribute(a)), p = __shots.peer, same = (a, rows) => String(ids(a)) === String(rows.map(r => r.id));'
    + ' const knocks = ["pc", "phone"].flatMap(k => p.knocks.filter(r => r.kind === k)), nearby = ids("data-nearby");'
    + ' return { shown: JSON.stringify(["data-pc", "data-phone", "data-knock", "data-nearby"].map(ids)), listed: same("data-pc", p.pcs) && same("data-phone", p.phones) && same("data-knock", knocks) && (nearby.length === 0 || same("data-nearby", p.nearby)) } })()'
  let bad = 0, measured = 0
  for (const w of [970, 580]) for (const lang of ['en', 'ko']) {
    // By the entries on the page: the first state that showed them, and its height.
    const wanted = new Map()
    const load = stale => open('plain&lang=' + lang + (stale ? '&stale=1' : ''), w, 750)
    await load(false)
    const measure = async (more, name) => {
      const { shown, listed } = await js(ROWS)
      // PCs nearby is emptied in some states; every other list shows what it holds.
      if (!listed) { bad++; console.log(w, lang, more, '·', name, 'does not show its entries') }
      const h = await js(REST), first = wanted.get(shown)
      measured++
      if (first === undefined) wanted.set(shown, { name: more + ' · ' + name, h, states: 1 })
      else { first.states++; if (h !== first.h) { bad++; console.log(w, lang, more, '·', name, h, 'not', first.h, 'as', first.name) } }
    }
    for (const more of await js('Object.keys(__shots.ENTRIES)')) {
      const show = set => js('__shots.push({ ...' + set + ', ...__shots.ENTRIES[' + JSON.stringify(more) + '] })')
      for (const [group, wants] of [['HEIGHTS', false], ['BLOCKS', true]]) for (const name of await js('Object.keys(__shots.' + group + ')')) {
        await show('__shots.' + group + '[' + JSON.stringify(name) + ']()')
        if (wants) await until(T('pc-state-line'), 5000); else await until('!' + T('pc-state-line'), 5000)
        await wait(120)
        await measure(more, name)
      }
      await show(H('as listed')); await until('!' + T('pc-state-line'), 5000)
      await gone(); await measure(more, 'daemon not reached'); await back()
    }
    await js('__shots.push(__shots.HEIGHTS["as listed"]())'); await wait(120)
    const texts = await js(T('pc-switch-line') + '.textContent')
    await load(true)
    await js('new Promise(r => setTimeout(r, 300))')
    if ((await js(T('pc-switch-line') + '.textContent')) === texts) throw new Error('the state is not said to be out of date')
    // The page of this load has the same rows but no phone: compared with the same state, read well.
    const stale = await js(REST)
    await js('__shots.push(__shots.peer)'); await wait(120)
    const fresh = await js(REST)
    if (stale !== fresh) { bad++; console.log(w, lang, 'out of date', stale, 'not', fresh) }
    for (const { name, h, states } of wanted.values()) {
      console.log(w, lang, 'height', h, 'in', states, 'states, first', name)
      if (states < 2) { bad++; console.log(w, lang, name, 'has nothing to be compared with') }
    }
  }
  console.log(bad === 0 ? 'PASS heights, ' + measured + ' measured' : 'FAIL heights: ' + bad)
  if (bad > 0) failed++
}

/** `set` = a state of `HEIGHTS` or `BLOCKS`; the picture as the window opens and, with -full added, of the whole page. */
const pageShot = (name, set, then = null, w = 970, query = '') => [name, async () => {
  await open('plain' + query, w, 750)
  await js('__shots.push((' + set + '))'); await wait(1300)
  if (then) await then()
  await shot(name); await fit(w); await shot(name + '-full')
}]
const H = key => '__shots.HEIGHTS[' + JSON.stringify(key) + ']()'
const withEntries = (key, ...names) => '({ ...' + H(key) + names.map(n => ', ...__shots.ENTRIES[' + JSON.stringify(n) + ']').join('') + ' })'
const ASK = 'two PCs and a phone ask'

const SHOTS = Object.fromEntries([
  ['heights', heights],
  pageShot('page-on', withEntries('all linked', 'five nearby')),
  pageShot('page-off', H('switch off')),
  pageShot('page-off-light', H('switch off'), null, 970, '&theme=light'),
  pageShot('page-off-e-ink', H('switch off'), null, 970, '&theme=e-ink'),
  pageShot('page-off-phones-on', H('switch off, phones on')),
  pageShot('page-dropped', H('all dropped')),
  pageShot('page-asking', withEntries('as listed', ASK, 'five nearby')),
  pageShot('page-asking-off', withEntries('switch off', ASK)),
  pageShot('page-unreached', withEntries('all linked', ASK), gone),
  ['tree-unreached', async () => { await open('tree', 460, 420, 'tree'); await js('__shots.connection(false)'); await wait(1300); await blur(); await shot('tree-unreached') }],
  pageShot('page-block', '__shots.BLOCKS["list changed outside"]()'),
  pageShot('page-endpoint', H('endpoint: no known cause'), () => click(T('pc-switch-line') + '.querySelector("button")')),
  pageShot('page-warning', H('two copies')),
  pageShot('page-narrow', H('switch off'), null, 580),
  ...Object.entries(APP_SHOTS),
  win('w-720', 720, 500), win('w-900', 900, 700), win('w-970', 970, 750), win('w-1100', 1100, 850),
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
