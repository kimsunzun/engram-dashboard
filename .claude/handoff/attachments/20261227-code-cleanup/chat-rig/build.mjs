// node build.mjs [label]   REPO=<worktree>   -> dist-<label>/ (minified) and dist-<label>-names/ (same production code, unminified + sourcemap, for the CPU profile)
import { createRequire } from 'node:module'
import { pathToFileURL, fileURLToPath } from 'node:url'
import path from 'node:path'
import fs from 'node:fs'
const HERE = path.dirname(fileURLToPath(import.meta.url))
const REPO = path.resolve(process.env.REPO ?? 'I:/Engram/apps/engram-dashboard-wt3')
const label = process.argv[2] ?? 'before'
const posix = (p) => p.replaceAll(path.sep, '/')
process.chdir(REPO)
process.env.NODE_ENV = 'production'
const esm = async (name) => { // ESM entry of a package installed in the repo
  const dir = path.join(REPO, 'node_modules', name), pkg = JSON.parse(fs.readFileSync(path.join(dir, 'package.json'), 'utf8'))
  const e = pkg.exports?.['.'] ?? pkg.exports
  const find = (x) => typeof x === 'string' ? x : x && (find(x.import) ?? find(x.default))
  return import(pathToFileURL(path.join(dir, find(e) ?? pkg.module ?? pkg.main)))
}
const { build } = await esm('vite')
const react = (await esm('@vitejs/plugin-react')).default
const tailwindcss = (await esm('@tailwindcss/vite')).default
const RIG = posix(path.join(HERE, 'rig'))
const swap = {
  name: 'rig-swap', enforce: 'pre',
  async resolveId(id, importer) {
    if (id.startsWith('@repo/')) return this.resolve(posix(REPO) + id.slice(5), importer, { skipSelf: true })
    // Bare imports of the rig files resolve as if written in the repo.
    if (importer && posix(importer).startsWith(RIG) && !/^[./@]/.test(id) && !path.isAbsolute(id)) return this.resolve(id, posix(REPO) + '/src/main.tsx', { skipSelf: true })
    if (/clientFactory(\.ts)?$/.test(id)) return RIG + '/fakeClient.js'
  },
}
for (const names of [false, true]) {
  const outDir = path.join(HERE, 'dist-' + label + (names ? '-names' : ''))
  await build({
    configFile: false, root: REPO, mode: 'production', publicDir: false, cacheDir: path.join(HERE, '.vite-cache'), logLevel: 'warn',
    plugins: [swap, react(), tailwindcss()],
    resolve: { alias: { '@': posix(REPO) + '/src' } },
    build: { outDir, emptyOutDir: true, minify: names ? false : 'esbuild', sourcemap: names, chunkSizeWarningLimit: 9999,
      rollupOptions: { input: RIG + '/main.jsx', output: { entryFileNames: 'app.js', chunkFileNames: '[name].js', assetFileNames: '[name][extname]' } } },
  })
  const css = fs.readdirSync(outDir).filter((f) => f.endsWith('.css'))
  fs.writeFileSync(path.join(outDir, 'index.html'), '<!doctype html><html lang="en" data-theme="dark"><head><meta charset="UTF-8"><title>rig</title>' +
    css.map((f) => '<link rel="stylesheet" href="/' + f + '">').join('') + '</head><body style="margin:0"><div id="root"></div><script type="module" src="/app.js"></script></body></html>')
  console.log(outDir, fs.readdirSync(outDir).filter((f) => !/KaTeX/.test(f)).map((f) => f + ' ' + fs.statSync(path.join(outDir, f)).size).join(', '))
}
