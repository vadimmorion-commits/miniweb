// Проверка на втором (виртуальном) мониторе: node tests/monitor.mjs X Y ШИРИНА ВЫСОТА [папка для снимков]
// Окно показывается только там и не становится активным.
// Мониторы сами не подключаем: переключение дёргает экран владельца. Запускать, только если второй уже есть.
import { spawn, execFileSync } from 'node:child_process'
import { createServer } from 'node:http'
import { mkdtempSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join, resolve } from 'node:path'

const [X, Y, W, H] = process.argv.slice(2, 6).map(Number)
const shots = process.argv[6]
const exe = resolve(import.meta.dirname, '../target/release/miniweb.exe')
const data = mkdtempSync(join(tmpdir(), 'miniweb-monitor-'))
const PORT = 9335
const sleep = (ms) => new Promise((r) => setTimeout(r, ms))
let failed = 0
const check = (name, ok, extra = '') => {
  console.log(`${ok ? 'да ' : 'НЕТ'}  ${name} ${extra}`)
  if (!ok) failed++
}
const server = createServer((q, r) => {
  r.writeHead(200, { 'content-type': 'text/html; charset=utf-8' })
  r.end('<!doctype html><title>Проверка монитора</title><body style="margin:0;background:#fd6;font:32px sans-serif"><div style="border:6px solid #06c;height:calc(100vh - 12px)">Страница: все четыре синие стороны должны быть видны</div>')
})
await new Promise((r) => server.listen(0, '127.0.0.1', r))

const targets = async () => (await (await fetch(`http://127.0.0.1:${PORT}/json/list`)).json()).filter((t) => t.type === 'page')
async function evaluate(target, expression) {
  const ws = new WebSocket(target.webSocketDebuggerUrl)
  await new Promise((ok, no) => ((ws.onopen = ok), (ws.onerror = no)))
  const reply = new Promise((ok) => (ws.onmessage = (e) => ok(JSON.parse(e.data))))
  ws.send(JSON.stringify({ id: 1, method: 'Runtime.evaluate', params: { expression, returnByValue: true } }))
  const r = await reply
  ws.close()
  return r.result?.result?.value
}
const ui = async () => (await targets()).find((t) => t.url.startsWith('data:'))
const page = async () => (await targets()).find((t) => t.url.startsWith('http://127.0.0.1'))
const send = async (cmd, args = {}) => evaluate(await ui(), `chrome.webview.postMessage(${JSON.stringify({ cmd, ...args })})`)
const sizes = async () => JSON.parse(await evaluate(await page(), 'JSON.stringify({ w: innerWidth, h: innerHeight, scale: devicePixelRatio, sw: screen.width, sh: screen.height })'))
const windowRect = (pid) => execFileSync('pwsh', ['-NoProfile', '-Command', `Add-Type -Name W -Namespace N -MemberDefinition '[DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(System.IntPtr c); [DllImport("user32.dll")] public static extern bool GetWindowRect(System.IntPtr h, out RECT r); [DllImport("user32.dll")] public static extern System.IntPtr GetForegroundWindow(); public struct RECT { public int L, T, R, B; }'
  [void][N.W]::SetProcessDpiAwarenessContext(-4); $p = Get-Process -Id ${pid}; $r = New-Object N.W+RECT; [void][N.W]::GetWindowRect($p.MainWindowHandle, [ref]$r); "$($r.L) $($r.T) $($r.R) $($r.B) $([N.W]::GetForegroundWindow() -eq $p.MainWindowHandle)"`]).toString().trim().split(' ')
// Снимаем только прямоугольник виртуального монитора.
const shot = (name) => shots && execFileSync('pwsh', ['-NoProfile', '-Command', `Add-Type -A System.Drawing; Add-Type -Name D -Namespace N -MemberDefinition '[DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(System.IntPtr c);'; [void][N.D]::SetProcessDpiAwarenessContext(-4)
  $b = New-Object System.Drawing.Bitmap(${W}, ${H}); $g = [System.Drawing.Graphics]::FromImage($b); $g.CopyFromScreen(${X}, ${Y}, 0, 0, $b.Size); $b.Save('${join(shots ?? '', name)}.png'); $g.Dispose(); $b.Dispose()`])

const proc = spawn(exe, ['--hidden', `--at=${X + 60},${Y + 40}`, `--data-dir=${data}`], { stdio: 'ignore', env: { ...process.env, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--mute-audio --remote-debugging-port=${PORT}` } })
try {
  while (!(await ui().catch(() => null))) await sleep(200)
  await sleep(1500)
  await send('navigate', { text: `http://127.0.0.1:${server.address().port}/` })
  await sleep(2500)
  const [l, t, r, b, active] = windowRect(proc.pid)
  check('окно на втором мониторе', Number(l) >= X && Number(r) <= X + W, `${l},${t} – ${r},${b}`)
  check('и не стало активным', active === 'False')
  const normal = await sizes()
  console.log(`   страница ${normal.w}×${normal.h}, масштаб ${normal.scale}, экран ${normal.sw}×${normal.sh}`)
  check('масштаб и размер страницы согласованы с окном', Math.abs(normal.w * normal.scale - (r - l)) < 40, `${normal.w * normal.scale} и ${r - l}`)
  shot('window')
  await send('testFullscreen', { on: true })
  await sleep(2000)
  const full = await sizes()
  check('на весь экран: страница во весь этот монитор', Math.round(full.w * full.scale) === W && Math.round(full.h * full.scale) === H, `${full.w * full.scale}×${full.h * full.scale}`)
  shot('fullscreen')
  await send('testFullscreen', { on: false })
  await sleep(1500)
  const after = await sizes()
  check('после выхода всё как было', after.w === normal.w && after.h === normal.h, `${after.w}×${after.h}`)
  const same = () => windowRect(proc.pid).slice(0, 4).join()
  console.log(`   окно до смены вида: ${same()}`)
  await send('set', { key: 'tabs', value: 'left' })
  await sleep(1500)
  console.log(`   вкладки слева: ${same()}, жив ${proc.exitCode === null}`)
  shot('left')
  await send('panel', { kind: 'settings' })
  await sleep(2500)
  console.log(`   настройки: ${same()}, жив ${proc.exitCode === null}`)
  check('после смены вида и настроек окно на месте', same().startsWith(`${l},${t}`), same())
  shot('settings')
  await send('viewEdit', { on: true })
  await send('set', { key: 'bar', value: 'bottom' })
  await send('palette', { key: 'warm' })
  await sleep(2500)
  shot('edit')
} finally {
  execFileSync('taskkill', ['/F', '/T', '/PID', String(proc.pid)], { stdio: 'ignore' })
  server.close()
  await sleep(1500)
  try {
    rmSync(data, { recursive: true, force: true, maxRetries: 20, retryDelay: 500 })
  } catch {}
  console.log(failed ? `Не прошло: ${failed}` : 'Всё прошло')
}
