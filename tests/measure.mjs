// Замер памяти и запуска на готовом exe без показа окна: node tests/measure.mjs
// Открывает настоящие сайты во временном профиле; личные данные не трогает.
import { spawn, execFileSync } from 'node:child_process'
import { mkdtempSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join, resolve } from 'node:path'

// Другой exe (например, прежнюю версию) можно дать первым аргументом.
const exe = resolve(process.argv[2] ?? join(import.meta.dirname, '../target/release/miniweb.exe'))
const data = mkdtempSync(join(tmpdir(), 'miniweb-measure-'))
const PORT = 9334
const sleep = (ms) => new Promise((r) => setTimeout(r, ms))
const SITES = ['https://ru.wikipedia.org/wiki/Браузер', 'https://uk.wikipedia.org/wiki/Київ', 'https://github.com/rust-lang/rust', 'https://www.bbc.com/news', 'https://stackoverflow.com/questions',
  'https://developer.mozilla.org/ru/', 'https://www.youtube.com/', 'https://rozetka.com.ua/', 'https://www.pravda.com.ua/', 'https://www.ukr.net/',
  'https://news.ycombinator.com/', 'https://docs.rs/serde', 'https://crates.io/', 'https://www.openstreetmap.org/', 'https://www.imdb.com/',
  'https://www.reddit.com/', 'https://habr.com/ru/', 'https://www.olx.ua/', 'https://sqlite.org/', 'https://www.theguardian.com/']

const ui = async () => {
  const list = await (await fetch(`http://127.0.0.1:${PORT}/json/list`)).json()
  return list.find((t) => t.type === 'page' && t.url.startsWith('data:'))
}
async function evaluate(expression) {
  const ws = new WebSocket((await ui()).webSocketDebuggerUrl)
  await new Promise((ok, no) => ((ws.onopen = ok), (ws.onerror = no)))
  const reply = new Promise((ok) => (ws.onmessage = (e) => ok(JSON.parse(e.data))))
  ws.send(JSON.stringify({ id: 1, method: 'Runtime.evaluate', params: { expression, returnByValue: true } }))
  const r = await reply
  ws.close()
  return r.result?.result?.value
}
const send = (cmd, args = {}) => evaluate(`chrome.webview.postMessage(${JSON.stringify({ cmd, ...args })})`)

let proc
async function start(...args) {
  const began = Date.now()
  proc = spawn(exe, ['--hidden', `--data-dir=${data}`, ...args], { stdio: 'ignore', env: { ...process.env, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--mute-audio --remote-debugging-port=${PORT}` } })
  while (!(await evaluate(`!!document.querySelector('form input')`).catch(() => false))) await sleep(50)
  return Date.now() - began
}
async function stop() {
  try {
    execFileSync('taskkill', ['/PID', String(proc.pid)], { stdio: 'ignore' })
  } catch {}
  for (let i = 0; i < 50 && proc.exitCode === null; i++) await sleep(200)
  await sleep(2000)
}

// Частная рабочая память всего дерева процессов — та же, что «Память» в диспетчере задач.
function memory() {
  const script = `$all = Get-CimInstance Win32_Process; $ids = @(${proc.pid}); do { $new = @($all | ? { $ids -contains $_.ParentProcessId -and $ids -notcontains $_.ProcessId } | % ProcessId); $ids += $new } while ($new.Count)
    $p = Get-CimInstance Win32_PerfRawData_PerfProc_Process | ? { $ids -contains $_.IDProcess }
    $own = ($p | ? { $_.IDProcess -eq ${proc.pid} }).WorkingSetPrivate
    '{0} {1} {2}' -f [int](($p | Measure-Object WorkingSetPrivate -Sum).Sum / 1MB), [int]($own / 1MB), @($p).Count`
  const [total, shell, processes] = execFileSync('pwsh', ['-NoProfile', '-Command', script]).toString().trim().split(' ')
  return `всего ${total} МБ, оболочка ${shell} МБ, процессов ${processes}`
}
const report = (what) => console.log(`${what}: ${memory()}`)
const os = () => execFileSync('pwsh', ['-NoProfile', '-Command', "$o = Get-CimInstance Win32_OperatingSystem; [int](100 - 100 * $o.FreePhysicalMemory / $o.TotalVisibleMemorySize)"]).toString().trim()

try {
  console.log(`занято памяти в системе перед замером: ${os()}%`)
  console.log(`первый запуск (списки разбираются): ${await start()} мс`)
  await stop()
  console.log(`повторный запуск (списки готовые): ${await start()} мс`)
  let open = 0
  for (const url of SITES) {
    if (open) await send('new')
    await send('navigate', { text: url })
    open++
    await sleep(6000)
    if (open === 1 || open === 5 || open === 20) {
      await sleep(10000)
      report(`${open} сайтов, все живые`)
    }
  }
  await stop()
  await start()
  await sleep(15000)
  report('20 вкладок после перезапуска, загружена одна')
  await stop()
  // Все, кроме активной, засыпают через 5 секунд, но не выгружаются.
  await start('--timers=5,100000')
  for (let i = 1; i <= 20; i++) {
    await send('activate', { id: i })
    await sleep(4000)
  }
  await sleep(40000)
  report('20 вкладок, 19 уснувших (при нехватке памяти часть уже выгружена)')
} finally {
  await stop()
  try {
    rmSync(data, { recursive: true, force: true, maxRetries: 20, retryDelay: 500 })
  } catch {
    console.log(`осталась папка ${data}`)
  }
}
