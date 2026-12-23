// Starts real engines and opens each one's interface in its own browser window.
import { spawn } from 'node:child_process'
import { mkdtempSync, mkdirSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { chromium } from 'playwright'
const BIN = process.env.HAMSAYE_NODE ?? new URL('../target/debug/hamsaye-node', import.meta.url).pathname
export const shots = process.env.SHOTS ?? join(tmpdir(), 'hamsaye-shots')
mkdirSync(shots, { recursive: true })
const root = mkdtempSync(join(tmpdir(), 'hamsaye-e2e-'))
const procs = new Set()
export const browser = await chromium.launch({ args: ['--use-fake-device-for-media-stream', '--use-fake-ui-for-media-stream', '--autoplay-policy=no-user-gesture-required'] })
export const problems = []
export async function engine(name, { discovery = true, args = [] } = {}) {
  const p = spawn(BIN, ['--data', join(root, name), '--port', '0', '--http-port', '0', '--name', name, '--team', String(process.pid), ...(discovery ? [] : ['--no-discovery']), ...args], { stdio: ['ignore', 'pipe', 'inherit'] })
  procs.add(p)
  const url = await new Promise((ok, no) => { let s = ''; p.stdout.on('data', (d) => { s += d; const m = /http:\S+/.exec(s); if (m) ok(m[0]) }); p.on('exit', () => no(new Error(name + ' exited'))) })
  return { name, url, p, dir: join(root, name), stop: () => new Promise((r) => { procs.delete(p); p.once('exit', r); p.kill('SIGINT') }) }
}
export async function window_(e, { w = 1280, h = 800, dark = false, phone = false } = {}) {
  const cx = await browser.newContext({ viewport: { width: w, height: h }, colorScheme: dark ? 'dark' : 'light', hasTouch: phone, isMobile: phone, deviceScaleFactor: phone ? 2 : 1, permissions: ['camera', 'microphone', 'clipboard-read', 'clipboard-write'] })
  const page = await cx.newPage()
  page.setDefaultTimeout(9000)
  page.on('pageerror', (x) => problems.push(`${e.name}: ${x.message}`))
  page.on('console', (m) => m.type() === 'error' && !/ERR_CONNECTION_REFUSED/.test(m.text()) && problems.push(`${e.name}: ${m.text()}`))
  await page.goto(e.url)
  await page.waitForSelector('.opt.main, .app')
  page.rpc = (m, p = {}) => page.evaluate(async ([m, p]) => { const w = new WebSocket('ws://' + location.host + '/ws'); await new Promise((r) => (w.onopen = r)); const o = await new Promise((r) => { w.onmessage = (x) => { const d = JSON.parse(x.data); if (d.id === 1) r(d) }; w.send(JSON.stringify({ id: 1, m, p })) }); w.close(); if (o.err !== undefined) throw new Error(o.err); return o.ok }, [m, p])
  page.shot = (n) => page.screenshot({ path: join(shots, n + '.png') })
  return page
}
let n = 0
export const ok = (what, v = true) => { if (!v) throw new Error('FAILED: ' + what); console.log(`  ok ${++n} ${what}`) }
export async function until(what, f, ms = 15000) {
  const t = Date.now(); let last
  while (Date.now() - t < ms) { try { last = await f(); if (last) { ok(`${what} (${((Date.now() - t) / 1000).toFixed(1)}s)`); return last } } catch (e) { last = e } await new Promise((r) => setTimeout(r, 120)) }
  throw new Error(`TIMEOUT: ${what}: ${last}`)
}
export async function finish(run) {
  let code = 0
  try { await run() } catch (e) { console.error(e); code = 1; let i = 0; for (const c of browser.contexts()) for (const p of c.pages()) await p.screenshot({ path: join(shots, `fail-${i++}.png`) }).catch(() => {}) }
  if (problems.length) { console.error('page errors:\n' + [...new Set(problems)].join('\n')); code = 1 }
  await browser.close()
  for (const p of procs) p.kill('SIGKILL')
  rmSync(root, { recursive: true, force: true })
  process.exit(code)
}
