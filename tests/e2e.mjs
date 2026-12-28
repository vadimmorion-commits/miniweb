// Проверка готового exe без показа окна: node tests/e2e.mjs
// Управляет панелью и страницами через отладочный порт WebView2.
import { spawn, execFileSync } from 'node:child_process'
import { createServer } from 'node:http'
import { mkdtempSync, rmSync, existsSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join, resolve } from 'node:path'

const exe = resolve(import.meta.dirname, '../target/release/miniweb.exe')
const data = mkdtempSync(join(tmpdir(), 'miniweb-e2e-'))
const PORT = 9333
const sleep = (ms) => new Promise((r) => setTimeout(r, ms))
const hits = {}
let failed = 0

const page = (title, body = '') => `<!doctype html><meta charset=utf-8><title>${title}</title>${body}`
const pages = {
  '/a': page('A'),
  '/b': page('B'),
  '/ads': page('Ads', '<script src="/prebid.js"></script>'),
  '/form': page('Form', '<input id=f>'),
  '/popup': page('Popup', '<script>opener && opener.postMessage("hi", "*")</script>'),
  '/opener': page('Opener', '<script>window.got="";onmessage=e=>got=e.data</script>'),
}
const server = createServer((q, r) => {
  hits[q.url] = (hits[q.url] || 0) + 1
  const body = pages[q.url]
  r.writeHead(body ? 200 : 404, { 'content-type': body ? 'text/html' : 'text/plain', 'cache-control': 'no-store' })
  r.end(body || '')
})
await new Promise((r) => server.listen(0, '127.0.0.1', r))
const base = `http://127.0.0.1:${server.address().port}`

function check(name, ok, extra = '') {
  console.log(`${ok ? 'да ' : 'НЕТ'}  ${name}${ok ? '' : ` ${extra}`}`)
  if (!ok) failed++
}

async function until(f, ms = 10000) {
  const end = Date.now() + ms
  for (;;) {
    const v = await f().catch(() => false)
    if (v || Date.now() > end) return v
    await sleep(150)
  }
}

const targets = async () => (await (await fetch(`http://127.0.0.1:${PORT}/json/list`)).json()).filter((t) => t.type === 'page')

async function evaluate(target, expression) {
  const ws = new WebSocket(target.webSocketDebuggerUrl)
  await new Promise((ok, no) => ((ws.onopen = ok), (ws.onerror = no)))
  const reply = new Promise((ok) => (ws.onmessage = (e) => ok(JSON.parse(e.data))))
  ws.send(JSON.stringify({ id: 1, method: 'Runtime.evaluate', params: { expression, returnByValue: true, awaitPromise: true, userGesture: true } }))
  const r = await Promise.race([reply, sleep(5000).then(() => ({}))])
  ws.close()
  return r.result?.result?.value
}

const ui = async () => (await targets()).find((t) => t.url.startsWith('data:'))
const site = async (path) => (await targets()).find((t) => t.url === base + path)
const inUi = async (js) => evaluate(await ui(), js)
const send = (cmd, args = {}) => inUi(`chrome.webview.postMessage(${JSON.stringify({ cmd, ...args })})`)
const state = () =>
  inUi(`({
    tabs: [...document.querySelectorAll('.tab')].map(t => ({ title: t.querySelector('.name span:last-child').textContent, idle: t.classList.contains('idle'), active: t.classList.contains('active') })),
    address: document.querySelector('form input').value,
    shield: document.querySelector('.shield')?.textContent.trim() ?? '',
    notice: document.querySelector('.notice')?.textContent ?? '',
  })`)
const titles = async () => (await state()).tabs.map((t) => t.title).join(',')
const activeTitle = async () => (await state()).tabs.find((t) => t.active)?.title

let proc
function start(...args) {
  proc = spawn(exe, ['--hidden', `--data-dir=${data}`, ...args], {
    env: { ...process.env, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${PORT}` },
    stdio: 'ignore',
  })
  return until(async () => (await state()).tabs.length, 20000)
}
const gone = () => until(async () => proc.exitCode !== null || proc.signalCode !== null)
async function kill() {
  execFileSync('taskkill', ['/F', '/T', '/PID', String(proc.pid)], { stdio: 'ignore' })
  await gone()
  await until(async () => !(await targets().then(() => true).catch(() => false)))
}
async function quit() {
  try {
    execFileSync('taskkill', ['/PID', String(proc.pid)], { stdio: 'ignore' })
  } catch {}
  const ok = await gone()
  await until(async () => !(await targets().then(() => true).catch(() => false)))
  return ok
}

try {
  check('запуск, одна пустая вкладка', (await start()) === 1)
  await send('navigate', { text: `${base}/a` })
  check('переход по адресу, заголовок на вкладке', await until(async () => (await titles()) === 'A'))
  check('адрес в строке', (await state()).address === `${base}/a`)

  await send('new')
  await send('navigate', { text: `${base}/opener` })
  check('вторая вкладка', await until(async () => (await titles()) === 'A,Opener'))

  await evaluate(await site('/opener'), `window.chrome?.webview?.postMessage({cmd:'new'})`)
  await sleep(500)
  const windows = execFileSync('pwsh', ['-NoProfile', '-File', join(import.meta.dirname, 'zorder.ps1'), String(proc.pid)]).toString().trim().split(/\r?\n/)
  check('панель лежит под страницами', windows.length === 3 && windows.at(-1) === 'Static', windows.join(' | '))

  check('страница не может командовать браузером', (await state()).tabs.length === 2)

  await evaluate(await site('/opener'), `open('${base}/popup'); 1`)
  check('всплывающее окно открывается вкладкой', await until(async () => (await titles()) === 'A,Opener,Popup'), await titles())
  check('связь с открывшей страницей сохраняется', await until(async () => (await evaluate(await site('/opener'), 'got')) === 'hi'))
  await evaluate(await site('/popup'), 'window.close()')
  check('window.close закрывает вкладку', await until(async () => (await titles()) === 'A,Opener'), await titles())

  await send('navigate', { text: `${base}/ads` })
  check('рекламный скрипт заблокирован', await until(async () => /[1-9]/.test((await state()).shield)) && !hits['/prebid.js'], `${(await state()).shield} ${hits['/prebid.js']}`)
  await send('toggleBlocker')
  check('выключение на сайте пропускает его', await until(async () => hits['/prebid.js'] > 0))
  await send('toggleBlocker')

  await send('navigate', { text: `${base}/b` })
  await until(async () => (await activeTitle()) === 'B')
  await sleep(1500)
  await kill()

  await start()
  check('после сбоя вкладки на месте', (await titles()) === 'A,B', await titles())
  check('после сбоя активная не грузится сама', !(await site('/b')) && (await state()).notice !== '')
  await send('activate', { id: 2 })
  check('по щелчку грузится', await until(async () => !!(await site('/b'))))

  check('обычное закрытие', await quit())
  await start()
  check('ленивое восстановление: только активная', (await until(async () => !!(await site('/b')))) && !(await site('/a')))

  execFileSync(exe, ['--hidden', `--data-dir=${data}`, `${base}/a`], { timeout: 10000 })
  check('второй запуск отдаёт адрес первому', await until(async () => (await state()).tabs.length === 3 && (await activeTitle()) === 'A'), await titles())
  await send('close', { id: 3 })
  check('закрытие вкладки', await until(async () => (await state()).tabs.length === 2))
  const size = async () => evaluate(await site('/b'), '[innerWidth, innerHeight]')
  const dark = async () => evaluate(await site('/b'), "matchMedia('(prefers-color-scheme: dark)').matches")
  // Панель перерисовывается после ответа программы, поэтому ждём элемент.
  const click = (selector) => until(() => inUi(`(e => e && (e.click(), true))(document.querySelector(${JSON.stringify(selector)}))`))
  await send('activate', { id: 2 })
  await until(async () => !!(await site('/b')))
  check('кнопки печати на панели нет', (await inUi(`!!document.querySelector('.bar [title^="Печать"]')`)) === false)
  const full = await size()
  const uiHeight = async () => inUi('innerHeight')
  check('панель — полоска сверху, когда больше не нужно', await until(async () => (await uiHeight()) <= 80), `${await uiHeight()}`)
  await click('[title^="Настройки"]')
  check('настройки открываются, страница уступает место', await until(async () => (await size())[0] < full[0] - 150), `${full} ${await size()}`)
  check('с настройками панель на всё окно', await until(async () => (await uiHeight()) > 300), `${await uiHeight()}`)
  check('печать внутри настроек', await inUi(`!!document.querySelector('aside [title="Ctrl+P"]')`))
  await click('aside fieldset:nth-of-type(2) label:nth-of-type(2) input')
  check('вкладки слева без перезапуска', await until(async () => (await inUi(`!!document.querySelector('.middle > .tabs.column:first-child')`))))
  await click('aside fieldset:nth-of-type(1) label:nth-of-type(3) input')
  check('тёмная тема доходит до сайта', await until(async () => (await dark()) === true))
  await click('[title^="Настройки"]')
  check('страница справа от вкладок', await until(async () => {
    const [w, h] = await size()
    return w < full[0] - 150 && h > full[1]
  }), `${full} ${await size()}`)
  await click('[title^="Настройки"]')
  await click('aside fieldset:nth-of-type(2) label:nth-of-type(1) input')
  await click('[title^="Настройки"]')
  check('вкладки снова сверху: полоска и та же страница', await until(async () => (await uiHeight()) <= 80 && String(await size()) === String(full)), `${await uiHeight()} ${await size()}`)
  await send('new')
  check('пустая вкладка панель не растягивает', (await until(async () => (await state()).tabs.length === 3)) && (await uiHeight()) <= 80, `${await uiHeight()}`)
  await click('.tab.active .x')
  await until(async () => (await state()).tabs.length === 2)
  await click('[title^="Настройки"]')
  await click('aside fieldset:nth-of-type(2) label:nth-of-type(2) input')
  await click('[title^="Настройки"]')
  await until(async () => inUi(`!!document.querySelector('.tabs.column')`))
  await sleep(1500)
  await quit()
  await start()
  await until(async () => !!(await site('/b')))
  const restoredTabs = await until(() => inUi(`!!document.querySelector('.tabs.column')`))
  const restoredTheme = await until(async () => (await dark()) === true)
  check('вид переживает перезапуск', restoredTabs && restoredTheme, `вкладки ${restoredTabs}, тема ${restoredTheme} ${JSON.stringify(await state())}`)
  await quit()

  // Сроки в секундах вместо минут.
  await start('--timers=5,25')
  await send('new')
  await send('navigate', { text: `${base}/form` })
  await until(async () => !!(await site('/form')))
  await evaluate(await site('/form'), `document.getElementById('f').value = 'набрано'`)
  await send('new')
  await send('navigate', { text: `${base}/a` })
  await until(async () => !!(await site('/a')))
  check('неактивная вкладка засыпает', await until(async () => (await state()).tabs[2].idle, 30000))
  check('уснувшая потом выгружается', await until(async () => !(await site('/b')) && !!(await site('/a')), 60000))
  await sleep(12000)
  check('с набранным в форме не выгружается', !!(await site('/form')))
  await send('activate', { id: 1 })
  check('выгруженная восстанавливается', await until(async () => (await activeTitle()) === 'A'))
  await quit()
} finally {
  try {
    await kill()
  } catch {}
  server.close()
  await sleep(1000)
  rmSync(data, { recursive: true, force: true, maxRetries: 10, retryDelay: 500 })
  console.log(failed ? `Не прошло: ${failed}` : 'Всё прошло', existsSync(data) ? `(осталась папка ${data})` : '')
  process.exit(failed ? 1 : 0)
}
