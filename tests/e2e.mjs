// Проверка готового exe без показа окна: node tests/e2e.mjs
// Управляет панелью и страницами через отладочный порт WebView2.
import { spawn, execFileSync } from 'node:child_process'
import { createServer } from 'node:http'
import { mkdirSync, mkdtempSync, rmSync, existsSync, readFileSync, readdirSync, writeFileSync, copyFileSync } from 'node:fs'
import { createHash } from 'node:crypto'
import { tmpdir, homedir } from 'node:os'
import { join, resolve } from 'node:path'

const exe = resolve(import.meta.dirname, '../target/release/miniweb.exe')
const data = mkdtempSync(join(tmpdir(), 'miniweb-e2e-'))
// Свой раздел реестра для проверки установки; в конце удаляется целиком.
const registryRoot = `Software\\miniweb-e2e-${process.pid}`
const PORT = 9333
const sleep = (ms) => new Promise((r) => setTimeout(r, ms))
const hits = {}
let failed = 0

const page = (title, body = '') => `<!doctype html><meta charset=utf-8><title>${title}</title>${body}`
const pages = {
  '/a': page('A'),
  '/iconic': page('Iconic', '<link rel=icon href="data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8DwHwAFBQIAX8jx0gAAAABJRU5ErkJggg==">'),
  '/b': page('B'),
  '/login': page('Login', '<form onsubmit="return false"><input id=u name=user autocomplete=username><input id=p type=password></form>'),
  // Изолированная страница того же сайта.
  '/boxed': page('Boxed', '<form><input id=u autocomplete=username><input id=p type=password></form>'),
  '/framed': page('Framed', '<iframe src="/login?inner"></iframe>'),
  '/login?inner': page('Inner', '<form><input id=u autocomplete=username><input id=p type=password></form>'),
  '/ads': page('Ads', '<script src="/prebid.js"></script>'),
  '/form': page('Form', '<input id=f>'),
  '/draft': page('Draft', '<div id=d contenteditable></div>'),
  // Скрипт против плашки YouTube на поддельной разметке.
  '/toast': page('Toast', `<script>${readFileSync(resolve(import.meta.dirname, '../crates/core/src/youtube-notice.js'), 'utf8')}</script><tp-yt-paper-toast id=t>Відео не завантажується?</tp-yt-paper-toast><tp-yt-paper-toast id=o>Додано в чергу</tp-yt-paper-toast>`),
  '/cosmetic': page('Cosmetic', '<div id=a class=ad-box>реклама</div><div id=b class=my-generic>реклама</div><div id=c>текст</div><script src="/my-block.js"></script>'),
  '/popup': page('Popup', '<script>opener && opener.postMessage("hi", "*")</script>'),
  '/opener': page('Opener', '<script>window.got="";onmessage=e=>got=e.data</script>'),
  // По этим меткам потом ищут следы приватной вкладки на диске.
  '/private-mark': page('PrivateTitleMark', '<form onsubmit="return false"><input id=u autocomplete=username><input id=p type=password></form>'),
  '/normal-mark': page('NormalTitleMark'),
  '/private-asleep': page('Asleep'),
  '/perm': page('Perm'),
  // Настоящее видео без файла: кадры рисует сама страница.
  '/clip': page('Clip', '<canvas id=c width=320 height=180></canvas><video id=v muted></video><script>const g = c.getContext("2d"); let n = 0; setInterval(() => { g.fillStyle = n++ % 2 ? "red" : "blue"; g.fillRect(0, 0, 320, 180) }, 200); v.srcObject = c.captureStream(); v.play()</script>'),
  '/tone': page('Tone', '<audio src=/tone.wav autoplay loop></audio>'),
  '/film': page('Film', '<video id=v src="/film.wav" controls autoplay preload=auto></video>'),
  '/links': page('Links', '<style>*{margin:0;padding:0}a,img,input,p{position:absolute;left:10px;width:200px;height:30px;display:block}</style><a id=l href="/a" style=top:10px>ссылка</a><a id=m href="/b#e2e-tab" style=top:50px>из меню</a><img id=i style=top:90px src="data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8DwHwAFBQIAX8jx0gAAAABJRU5ErkJggg=="><input id=f style=top:130px><p style=top:170px>пусто</p><a id=d href="file:///C:/Windows/win.ini" style=top:210px>файл</a>'),
}
// Видео для «запоминать место»: 90 секунд тишины в WAV, проигрывает обычный <video>.
const film = (() => {
  const data = Buffer.alloc(90 * 8000, 128)
  const head = Buffer.alloc(44)
  head.write('RIFF', 0)
  head.writeUInt32LE(36 + data.length, 4)
  head.write('WAVEfmt ', 8)
  for (const [at, value] of [[16, 16], [24, 8000], [28, 8000]]) head.writeUInt32LE(value, at)
  for (const [at, value] of [[20, 1], [22, 1], [32, 1], [34, 8]]) head.writeUInt16LE(value, at)
  head.write('data', 36)
  head.writeUInt32LE(data.length, 40)
  return Buffer.concat([head, data])
})()
const tone = (() => {
  const wave = Buffer.from(film)
  for (let i = 44; i < wave.length; i++) wave[i] = 128 + Math.round(2 * Math.sin(i / 3))
  return wave
})()
// Поддельный выпуск для проверки обновления. Настоящую программу по голому HTTP антивирус обрывает,
// поэтому «новая версия» здесь — пустышка с заголовком программы; перед перезапуском кладём настоящую.
const fresh = Buffer.concat([Buffer.from('MZ'), Buffer.alloc(300 * 1024), Buffer.from('NEW-VERSION')])
let release = null
const server = createServer((q, r) => {
  hits[q.url] = (hits[q.url] || 0) + 1
  if (q.url === '/release/latest') {
    r.writeHead(release ? 200 : 404, { 'content-type': 'application/json' })
    return r.end(release ? JSON.stringify(release) : '{"message":"Not Found"}')
  }
  if (q.url === '/release/miniweb.exe') return r.end(fresh)
  // С перемоткой: без ответа на часть файла проигрыватель не переходит по времени.
  if (q.url === '/tone.wav') {
    r.writeHead(200, { 'content-type': 'audio/wav', 'content-length': tone.length })
    return r.end(tone)
  }
  if (q.url === '/film.wav') {
    const range = /bytes=(\d+)-(\d*)/.exec(q.headers.range ?? '')
    const from = range ? Number(range[1]) : 0
    const to = range?.[2] ? Number(range[2]) : film.length - 1
    r.writeHead(range ? 206 : 200, { 'content-type': 'audio/wav', 'accept-ranges': 'bytes', 'content-length': to - from + 1, ...(range && { 'content-range': `bytes ${from}-${to}/${film.length}` }) })
    return r.end(film.subarray(from, to + 1))
  }
  // Не отвечает никогда: окно с таким адресом остаётся пустым.
  if (q.url === '/hang') return
  const body = pages[q.url]
  // Эти браузер вправе держать в кэше час.
  if (q.url.startsWith('/cached') || q.url === '/sw.js') {
    const kind = q.url.endsWith('.js') ? 'text/javascript' : q.url === '/cached' ? 'text/html' : 'text/plain'
    r.writeHead(200, { 'content-type': kind, 'cache-control': q.url === '/sw.js' ? 'no-cache' : 'max-age=3600' })
    return r.end(q.url === '/cached' ? page('Cached', '<script src="/cached.js"></script>') : '/**/')
  }
  if (q.url === '/boxed') r.setHeader('content-security-policy', 'sandbox allow-scripts allow-forms')
  if (q.url === '/file.bin') {
    r.writeHead(200, { 'content-type': 'application/octet-stream', 'content-disposition': 'attachment; filename="miniweb-e2e-file.bin"' })
    return r.end('x'.repeat(2048))
  }
  // Медленная большая загрузка: 30 МБ кусками, чтобы успеть отменить.
  if (q.url === '/slow.bin') {
    r.writeHead(200, { 'content-type': 'application/octet-stream', 'content-length': 30 * 1024 * 1024, 'content-disposition': 'attachment; filename="miniweb-e2e-slow.bin"' })
    const timer = setInterval(() => r.write(Buffer.alloc(64 * 1024)), 100)
    return r.on('close', () => clearInterval(timer))
  }
  r.writeHead(body ? 200 : 404, { 'content-type': body ? 'text/html' : 'text/plain', 'cache-control': 'no-store' })
  r.end(body || '')
})
await new Promise((r) => server.listen(0, '127.0.0.1', r))
const base = `http://127.0.0.1:${server.address().port}`

function check(name, ok, extra = '') {
  console.log(`${ok ? 'да ' : 'НЕТ'}  ${name}${ok ? '' : ` ${extra}`}`)
  if (!ok) failed++
}

// У нового профиля списки блокировщика разбираются после запуска, и страница может перезагрузиться:
// ждём, пока разбор ляжет в кэш, иначе перезагрузка снимет вопрос или ответ.
async function ready(dir) {
  const cache = join(dir, 'cache')
  await until(async () => existsSync(cache) && readdirSync(cache).some((f) => f.endsWith('.bin')), 60000)
  await sleep(2000)
}

async function until(f, ms = 10000) {
  const end = Date.now() + ms
  for (;;) {
    const v = await f().catch(() => false)
    if (v || Date.now() > end) return v
    await sleep(150)
  }
}

// Нажатие мышью внутри страницы: окно скрыто, настоящий указатель не двигается.
async function press(target, button, x, y) {
  const ws = new WebSocket(target.webSocketDebuggerUrl)
  await new Promise((ok, no) => ((ws.onopen = ok), (ws.onerror = no)))
  let id = 0
  for (const type of ['mousePressed', 'mouseReleased']) {
    const reply = new Promise((ok) => (ws.onmessage = ok))
    ws.send(JSON.stringify({ id: ++id, method: 'Input.dispatchMouseEvent', params: { type, button, x, y, clickCount: 1 } }))
    await Promise.race([reply, sleep(3000)])
  }
  ws.close()
}

// Палец вбок по элементу: `dx` меньше нуля — влево.
const finger = (selector, dx) =>
  `(() => { const n = document.querySelector(${JSON.stringify(selector)}); const t = (x) => new Touch({ identifier: 1, target: n, clientX: x, clientY: 200 }); n.dispatchEvent(new TouchEvent('touchstart', { bubbles: true, touches: [t(400)] })); n.dispatchEvent(new TouchEvent('touchend', { bubbles: true, changedTouches: [t(${400 + dx})] })) })()`

const targets = async () => (await (await fetch(`http://127.0.0.1:${PORT}/json/list`)).json()).filter((t) => t.type === 'page')

// `userGesture`: считать нажатием человека. Проверке «само не заиграло» это не годится.
async function evaluate(target, expression, userGesture = true) {
  const ws = new WebSocket(target.webSocketDebuggerUrl)
  await new Promise((ok, no) => ((ws.onopen = ok), (ws.onerror = no)))
  const reply = new Promise((ok) => (ws.onmessage = (e) => ok(JSON.parse(e.data))))
  ws.send(JSON.stringify({ id: 1, method: 'Runtime.evaluate', params: { expression, returnByValue: true, awaitPromise: true, userGesture } }))
  const r = await Promise.race([reply, sleep(5000).then(() => ({}))])
  ws.close()
  return r.result?.result?.value
}

// Оба вида интерфейса — data:-страницы, различаются пометкой в разметке.
async function view(name) {
  // Вшитую страницу движок иногда называет не `data:…`, а `about:blank`: узнаём её по названию.
  for (const t of (await targets()).filter((t) => t.url.startsWith('data:') || (t.url === 'about:blank' && t.title === 'miniweb')))
    // Боковая панель может закрываться прямо сейчас: такую цель пропускаем.
    // Спрятанный список вкладок держат готовым: для проверок он закрыт.
    if ((await evaluate(t, "'parked' in document.documentElement.dataset ? null : document.documentElement.dataset.view || 'strip'").catch(() => null)) === name) return t
}
const ui = () => view('strip')
const side = () => view('side')
const inSide = async (js) => evaluate(await side(), js)
const clickSide = (selector) => until(() => inSide(`(e => e && (e.click(), true))(document.querySelector(${JSON.stringify(selector)}))`))
const choose = (selector, value) =>
  until(() => inSide(`(e => e && (e.value = ${JSON.stringify(value)}, e.dispatchEvent(new Event('change', { bubbles: true })), true))(document.querySelector(${JSON.stringify(selector)}))`))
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
// Обновление проверяется на копии exe: настоящий файл не заменяется.
let program = exe
// Проверке значка звука нужен движок без `--mute-audio`: тогда немоту держит сама программа (`MINIWEB_SILENT`).
let silent = false
function start(...args) {
  proc = spawn(program, ['--hidden', `--data-dir=${data}`, ...args], {
    env: { ...process.env, ...(silent ? { MINIWEB_SILENT: '1' } : {}), WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `${silent ? '' : '--mute-audio '}--remote-debugging-port=${PORT}` },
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

// Проверки не должны отнимать клавиатуру: при первом же захвате активного окна всё останавливаем.
const watcher = spawn('pwsh', ['-NoProfile', '-File', join(import.meta.dirname, 'focus.ps1'), data], { stdio: ['ignore', 'pipe', 'inherit'], windowsHide: true })
await new Promise((ready) => watcher.stdout.on('data', (out) => {
  if (String(out).includes('ready')) ready()
  if (String(out).includes('stolen')) {
    console.log('НЕТ  окно проверок стало активным; проверки остановлены:', String(out).trim())
    execFileSync('taskkill', ['/F', '/T', '/PID', String(proc.pid)], { stdio: 'ignore' })
    process.exit(1)
  }
}))

try {
  check('запуск, одна пустая вкладка', (await start()) === 1)
  await inUi(`document.querySelector('.tabs .incognito-new').click()`)
  check('кнопка приватной вкладки рядом с «+»', await until(() => inUi(`!!document.querySelector('.tab.private.active') && document.querySelectorAll('.tab').length === 2`)))
  await inUi(`document.querySelector('.tab.private .x').click()`)
  await until(async () => (await state()).tabs.length === 1)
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

  // Открывшая страница может рисовать в пустом окне: чужого адреса над её рисунком быть не должно.
  const far = base.replace('127.0.0.1', 'localhost')
  const fake = async (name) => {
    await evaluate(await site('/opener'), `new Promise((ok) => setTimeout(() => { w.document.write('<title>${name}</title>подделка'); ok(1) }, 700))`)
    return until(async () => (await activeTitle()) === name)
  }
  await evaluate(await site('/opener'), `w = open('${far}/hang'); 1`)
  await until(async () => (await state()).tabs.length === 3)
  check('подделка в окне, которое ещё грузится, чужим адресом не прикрыта', (await fake('Fake1')) && (await state()).address === 'about:blank', JSON.stringify(await state()))
  await evaluate(await site('/opener'), `w.close(); w = open('${far}/b'); 1`)
  check('настоящая страница в таком окне показана со своим адресом', await until(async () => (await state()).address === `${far}/b`), JSON.stringify(await state()))
  await evaluate(await site('/opener'), `w.location = 'about:blank'; 1`)
  check('и в окне, которое вернули на пустую страницу', (await fake('Fake2')) && (await state()).address === 'about:blank', JSON.stringify(await state()))
  await evaluate(await site('/opener'), `w.close(); 1`)
  await until(async () => (await titles()) === 'A,Opener')

  await send('navigate', { text: `${base}/ads` })
  check('рекламный скрипт заблокирован', await until(async () => /[1-9]/.test((await state()).shield)) && !hits['/prebid.js'], `${(await state()).shield} ${hits['/prebid.js']}`)
  await send('panel', { kind: 'blocker' })
  check('журнал показывает заблокированное', await until(async () => (await inSide(`document.querySelector('li span')?.textContent`))?.includes('127.0.0.1')))
  await choose('#site-level', 'off')
  check('выключение на сайте пропускает его', await until(async () => hits['/prebid.js'] > 0))
  await choose('#site-level', '')
  const before = hits['/prebid.js']
  await sleep(1500)
  await clickSide('li button')
  check('разрешение из журнала пропускает домен', await until(async () => hits['/prebid.js'] > before))
  await send('panel', { kind: 'settings' })
  await until(() => inSide(`!!document.querySelector('textarea')`))
  await inSide(`(t => { t.value = '/my-block.js\\n127.0.0.1##.ad-box\\n##.my-generic'; t.dispatchEvent(new Event('input', { bubbles: true })) })(document.querySelector('textarea'))`)
  await clickSide('#save-rules')
  await sleep(500)
  await send('navigate', { text: `${base}/cosmetic` })
  const shown = async () => evaluate(await site('/cosmetic'), `['a','b','c'].map(i => getComputedStyle(document.getElementById(i)).display).join()`)
  check('свои правила скрывают блоки на странице', await until(async () => (await shown()) === 'none,none,block'), await shown())
  check('своё сетевое правило блокирует', !hits['/my-block.js'], `${hits['/my-block.js']}`)
  await choose('#level', 'off')
  check('выключение блокировки для всех', await until(async () => (await shown()) === 'block,block,block' && hits['/my-block.js'] > 0), await shown())
  await choose('#level', 'max')
  check('максимальный уровень', await until(async () => (await shown()) === 'none,none,block'), await shown())
  await choose('#level', 'standard')
  await send('panel')
  check('закрытая боковая панель уничтожена', await until(async () => !(await side())))

  // Смена уровня ещё может перезагружать страницу после разбора списков: ждём, иначе она отменит переход.
  await sleep(2000)
  await send('navigate', { text: `${base}/toast` })
  const toast = async () => evaluate(await site('/toast'), `['t','o'].map(i => getComputedStyle(document.getElementById(i)).display === 'none').join()`)
  check('плашка «не завантажується» скрыта, другие нет', await until(async () => (await toast()) === 'true,false'), await toast())
  await evaluate(await site('/toast'), `document.getElementById('t').textContent = 'Збережено'`)
  check('та же рамка с другим текстом снова видна', await until(async () => (await toast()) === 'false,false'), await toast())

  await send('navigate', { text: `${base}/b` })
  await until(async () => (await activeTitle()) === 'B')
  await sleep(2500)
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
  check('панель — полоска сверху', await until(async () => (await uiHeight()) <= 80), `${await uiHeight()}`)
  const gear = () => click('[title^="Настройки"]')
  await gear()
  check('настройки открываются, страница уступает место', await until(async () => (await size())[0] < full[0] - 150), `${full} ${await size()}`)
  check('верхняя панель при этом остаётся полоской', (await uiHeight()) <= 80, `${await uiHeight()}`)
  check('кнопки окна в ряду вкладок', await inUi(`!!document.querySelector('.tabs .window .close')`))
  await clickSide('#frame')
  check('заголовок Windows включается, свои кнопки уходят', await until(async () => !(await inUi(`!!document.querySelector('.window')`))))
  await clickSide('#frame')
  await until(() => inUi(`!!document.querySelector('.tabs .window')`))
  check('печать внутри настроек', await until(() => inSide(`!!document.querySelector('[title="Ctrl+P"]')`)))
  await clickSide('fieldset:nth-of-type(3) label:nth-of-type(2) input')
  check('вкладки слева без перезапуска', await until(async () => inUi(`!!document.querySelector('.middle > .tabs.column:first-child')`)))
  const columnWidth = () => inUi(`Math.round(document.querySelector('.tabs.column').getBoundingClientRect().width)`)
  const visible = (css) => inUi(`getComputedStyle(document.querySelector('${css}')).display !== 'none'`)
  check('в боковой колонке кнопки новой и приватной', await inUi(`!!document.querySelector('.tabs.column .new') && !!document.querySelector('.tabs.column .incognito-new')`))
  check('боковые вкладки по умолчанию значками', (await columnWidth()) === 44 && !(await visible('.tab .name span:last-child')) && !(await visible('.tab .x')))
  check('название есть в подсказке', (await inUi(`document.querySelector('.tab.active .name').title`)) === (await activeTitle()))
  const narrow = (await size())[0]
  // Тянем край колонки мышью.
  const drag = (to) => inUi(`(() => { const g = document.querySelector('.grip'); g.setPointerCapture = () => {};
    const fire = (type, x) => g.dispatchEvent(new PointerEvent(type, { bubbles: true, clientX: x, pointerId: 1 }));
    fire('pointerdown', 46); fire('pointermove', ${to}); fire('pointerup', ${to}) })()`)
  await drag(250)
  check('край тянется, страница уступает', await until(async () => (await columnWidth()) === 250 && (await size())[0] < narrow - 150), `${await columnWidth()} ${await size()}`)
  check('в широкой колонке есть названия и крестики', (await visible('.tab .name span:last-child')) && (await visible('.tab .x')))
  await drag(900)
  check('шире предела не тянется', await until(async () => (await columnWidth()) === 400), `${await columnWidth()}`)
  await drag(20)
  check('до конца влево: снова значки', await until(async () => (await columnWidth()) === 44 && (await size())[0] === narrow), `${await columnWidth()}`)
  await drag(180)
  await until(async () => (await columnWidth()) === 180)
  await clickSide('fieldset:nth-of-type(2) label:nth-of-type(3) input')
  check('тёмная тема доходит до сайта', await until(async () => (await dark()) === true))
  await gear()
  check('страница справа от вкладок', await until(async () => {
    const [w, h] = await size()
    return w < full[0] - 150 && h > full[1]
  }), `${full} ${await size()}`)
  await gear()
  await clickSide('fieldset:nth-of-type(3) label:nth-of-type(1) input')
  await until(async () => (await uiHeight()) <= 80)
  await gear()
  check('вкладки снова сверху: полоска и та же страница', await until(async () => (await uiHeight()) <= 80 && String(await size()) === String(full)), `${await uiHeight()} ${await size()}`)
  await send('new')
  check('на пустой вкладке панель растянута ради быстрого доступа', (await until(async () => (await state()).tabs.length === 3 && (await uiHeight()) > 300 && inUi(`!!document.querySelector('.dial #dial-add')`))), `${await uiHeight()}`)
  await click('.tab.active .x')
  await until(async () => (await state()).tabs.length === 2)
  await gear()
  await clickSide('fieldset:nth-of-type(3) label:nth-of-type(2) input')
  await until(async () => inUi(`!!document.querySelector('.tabs.column')`))
  await gear()
  await sleep(1500)
  await quit()
  await start()
  await until(async () => !!(await site('/b')))
  const restoredTabs = await until(() => inUi(`!!document.querySelector('.tabs.column')`))
  check('ширина вкладок запомнена', await until(() => inUi(`document.querySelector('.tabs.column')?.getBoundingClientRect().width === 180`)))
  const restoredTheme = await until(async () => (await dark()) === true)
  check('вид переживает перезапуск', restoredTabs && restoredTheme, `вкладки ${restoredTabs}, тема ${restoredTheme}`)
  // Скрытые вкладки: ряда нет, список выезжает поверх страницы.
  await send('set', { key: 'tabs', value: 'left' })
  await send('set', { key: 'tabs', value: 'hidden' })
  check('ряда вкладок нет, есть кнопка со счётчиком', await until(() => inUi(`!document.querySelector('.tabs') && document.querySelector('.count')?.textContent.includes('2') && !!document.querySelector('.bar .window')`)))
  check('при скрытых вкладках кнопки новой и приватной на панели', await inUi(`!!document.querySelector('.bar .new') && !!document.querySelector('.bar .incognito-new')`))
  await sleep(700) // страница ещё может расширяться после ряда вкладок
  const wide = await until(async () => (await size())[0])
  const count = await inUi(`document.querySelector('.count').textContent`)
  const opened = Date.now()
  await click('.count')
  const listed = () => inSide(`[...document.querySelectorAll('.tab .name span')].map(e => e.textContent).join()`)
  check('список вкладок выезжает', await until(async () => ((await listed()) ?? '').includes('B')), `${await listed()}`)
  console.log(`   открылся за ${Date.now() - opened} мс`)
  check('страницу он не сдвигает', (await size())[0] === wide, `${wide} ${await size()}`)
  await inSide(`(() => { const i = document.getElementById('search'); i.value = 'b'; i.dispatchEvent(new Event('input', { bubbles: true })) })()`)
  check('поиск по вкладкам', await until(async () => (await listed()) === 'B'), `${await listed()}`)
  await inSide(`document.getElementById('search').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }))`)
  check('Enter открывает найденную и закрывает список', await until(async () => !(await side()) && (await inUi(`document.querySelector('input').value`)).endsWith('/b')))
  await click('.count')
  await until(async () => !!(await listed()))
  await inSide(`document.getElementById('new-tab').click()`)
  check('новая вкладка из списка', await until(async () => !(await side()) && (await inUi(`document.querySelector('.count').textContent`)) !== count))
  await click('.count')
  await until(async () => !!(await listed()))
  await inSide(`[...document.querySelectorAll('.tab')].at(-1).querySelector('.x').click()`)
  check('закрытие из списка: он остаётся', await until(async () => (await inUi(`document.querySelector('.count').textContent`)) === count) && !!(await side()))
  await click('.count')
  check('кнопка закрывает список', await until(async () => !(await side())))
  const viewCount = async () => (await targets()).filter((t) => t.url.startsWith('data:') || (t.url === 'about:blank' && t.title === 'miniweb')).length
  const keptBefore = await viewCount()
  await click('.count')
  check('второй раз список не создаётся заново', await until(async () => !!(await listed())) && (await viewCount()) === keptBefore, `${keptBefore} ${await viewCount()}`)
  check('и поиск в нём снова пустой', (await inSide(`document.getElementById('search').value`)) === '')
  await clickSide('#tabs-size')
  check('список одними значками', await until(async () => (await inSide(`innerWidth`)) === 48 && (await inSide(`!!document.querySelector('.slim') && !document.getElementById('search')`))), `${await inSide(`innerWidth`)}`)
  await clickSide('#tabs-size')
  check('и обратно с названиями', await until(async () => (await inSide(`innerWidth`)) === 300 && !!(await listed())), `${await inSide(`innerWidth`)}`)
  await click('.count')
  await until(async () => !(await side()))

  // Видео на весь экран: панели уходят, страница занимает монитор.
  await send('set', { key: 'tabs', value: 'top' })
  await send('activate', { id: 2 })
  await sleep(700) // ряд вкладок вернулся не сразу
  const [bw, bh] = await until(async () => (await uiHeight()) <= 80 && (await size()))
  const monitor = async () => String(await evaluate(await site('/b'), '[screen.width, screen.height]'))
  // Без фокуса WebView2 не даёт странице весь экран (а фокус скрытое окно не берёт), поэтому просьбу изображаем.
  await send('testFullscreen', { on: true })
  check('на весь экран: страница во весь монитор', await until(async () => String(await size()) === (await monitor())), `${await size()} ${await monitor()}`)
  await send('testFullscreen', { on: false })
  check('после выхода всё как было', await until(async () => String(await size()) === String([bw, bh])), `${await size()} ${bw},${bh}`)
  // F11: нажать клавишу скрытому окну нечем, ту же команду берём из поиска.
  const f11 = async () => {
    await send('panel', { kind: 'search' })
    await until(() => inSide(`!!document.getElementById('find')`))
    await inSide(`(() => { const i = document.getElementById('find'); i.value = 'полный экран'; i.dispatchEvent(new Event('input', { bubbles: true })) })()`)
    await until(async () => (await inSide(`document.querySelector('li .row span')?.textContent`))?.includes('F11'))
    await inSide(`document.querySelector('li .row').click()`)
  }
  await f11()
  check('F11: страница во весь монитор', await until(async () => String(await size()) === (await monitor())), `${await size()} ${await monitor()}`)
  await f11()
  check('F11 ещё раз: всё как было', await until(async () => String(await size()) === String([bw, bh])), `${await size()} ${bw},${bh}`)
  // Пароли.
  const SECRET = 'S3cret-pw-123'
  const port = new URL(base).port
  const pw = (message) => inSide(`chrome.webview.postMessage(${JSON.stringify(message)})`)
  const status = () => inSide(`document.getElementById('pw-status')?.textContent ?? ''`)
  const fields = async (path, root = 'document') => evaluate(await site(path), `[${root}.getElementById('u').value, ${root}.getElementById('p').value].join()`)
  const keys = () => inUi(`document.querySelector('.keys')?.textContent.trim() ?? ''`)
  await send('navigate', { text: `${base}/login` })
  await until(async () => !!(await site('/login')))
  await send('pwAdd', { url: base, username: 'чужая команда', password: 'x' })
  await send('panel', { kind: 'passwords' })
  await until(async () => (await inSide(`!!document.getElementById('pw-add')`)))
  check('верхней панели пароли не доверены', (await inSide(`document.querySelectorAll('.login').length`)) === 0)
  const has = (css) => inSide(`!!document.querySelector('${css}')`)
  const type = (css, value) => inSide(`(() => { const e = document.querySelector('${css}'); e.value = '${value}'; e.dispatchEvent(new Event('input', { bubbles: true })) })()`)
  const revealed = () => inSide(`document.querySelector('.login code')?.textContent ?? ''`)
  const unlock = async (password, again) => {
    await type('#pw-master', password)
    if (again !== undefined) await type('#pw-repeat', again)
    await inSide(`document.getElementById('pw-unlock').click()`)
  }
  await pw({ cmd: 'pwImport', text: `name,url,username,password\nhere,${base}/login,me,${SECRET}\nother,https://bank.test/,you,other-pw\n` })
  check('без Windows Hello до загрузки паролей просят придумать мастер-пароль', (await until(() => has('#pw-repeat'))) && (await inSide(`document.querySelectorAll('.login').length`)) === 0 && (await status()).includes('Придумайте'), await status())
  await unlock('master-1', 'другое')
  await sleep(500)
  check('повтор не совпал — ничего не загружено', (await has('#pw-repeat')) && (await inSide(`document.querySelectorAll('.login').length`)) === 0)
  await unlock('master-1', 'master-1')
  check('импорт CSV', await until(async () => (await status()).startsWith('Загружено: 2, пропущено: 0')), await status())
  check('значок ключа на своём сайте', await until(async () => (await keys()) === '1'), await keys())
  check('в панели нет самих паролей', !(await inSide('document.body.innerHTML')).includes(SECRET))
  await inSide(`document.querySelector('.login .fill').click()`)
  check('заполнение формы', await until(async () => (await fields('/login')) === `me,${SECRET}`), await fields('/login'))
  await inSide(`document.querySelector('.login .show').click()`)
  check('пароль показан без повторного вопроса', await until(async () => (await revealed()) === SECRET), await revealed())
  await inSide(`document.getElementById('pw-lock-now').click()`)
  await until(async () => !(await has('#pw-lock-now')) && (await revealed()) === '')
  await inSide(`document.querySelector('.login .show').click()`)
  await until(() => has('#pw-master'))
  await unlock('master-2')
  check('неверный мастер-пароль не открывает', await until(async () => (await status()).includes('Неверный')) && (await revealed()) === '')
  await unlock('master-1')
  check('верный открывает', await until(async () => (await revealed()) === SECRET))
  // Изменение записи и придуманный пароль.
  const change = async (username, password) => {
    await inSide(`document.querySelector('.login .edit').click()`)
    await until(() => has('#pw-edit-user'))
    await type('#pw-edit-user', username)
    if (password !== '') await type('#pw-edit-pass', password)
    await inSide(`document.getElementById('pw-edit-save').click()`)
  }
  await inSide(`document.getElementById('pw-invent').click()`)
  await sleep(200)
  const invented = await inSide(`document.getElementById('pw-pass').value`)
  check('пароль придумывается: 16 знаков разных видов', invented.length === 16 && [/[a-z]/, /[A-Z]/, /\d/, /[^a-zA-Z0-9]/].every((r) => r.test(invented)), invented)
  await type('#pw-pass', '')
  await change('renamed', '')
  check('имя записи меняется', await until(async () => (await status()).includes('изменена') && (await inSide(`document.querySelector('.login').textContent`)).includes('renamed')), await status())
  await change('me', '')
  await until(async () => (await inSide(`document.querySelector('.login').textContent`)).includes('me'))

  // Тот же сервер под другим именем — другой сайт.
  const other = `http://localhost:${port}/login`
  await send('navigate', { text: other })
  const foreign = () => targets().then((l) => l.find((t) => t.url === other))
  await until(async () => !!(await foreign()))
  check('на чужом сайте ключа нет', await until(async () => (await keys()) === '0' || (await keys()) === ''), await keys())
  for (const n of [1, 2]) await pw({ cmd: 'pwFill', id: n })
  await sleep(1000)
  check('чужой сайт не заполняется даже по прямой команде', (await evaluate(await foreign(), `document.getElementById('p').value`)) === '')

  await send('navigate', { text: `${base}/framed` })
  await until(async () => (await keys()) === '1')
  await until(async () => (await evaluate(await site('/framed'), `!!document.querySelector('iframe').contentDocument.getElementById('p')`)))
  await inSide(`document.querySelector('.login .fill').click()`)
  await sleep(1000)
  check('вложенная рамка не заполняется', (await fields('/framed', `document.querySelector('iframe').contentDocument`)) === ',')

  await send('navigate', { text: `${base}/boxed` })
  await until(async () => (await keys()) === '1' && !!(await site('/boxed')))
  await inSide(`document.querySelector('.login .fill').click()`)
  await sleep(1000)
  check('изолированная (sandbox) страница не заполняется', (await fields('/boxed')) === ',', await fields('/boxed'))

  await pw({ cmd: 'pwImport', text: `url,username,password\n${base}/login,me,old-password\n` })
  check('импорт не затирает имеющийся пароль', await until(async () => (await status()).includes('С другим паролем уже есть: 1')), await status())
  // Страница чужого сайта подменяет разбор массивов и ловит всё, что через него проходит.
  const fill = readFileSync(resolve(import.meta.dirname, '../crates/shell/src/fill.js'), 'utf8')
  const spy = await evaluate(await site('/boxed'), `(() => { const seen = [], real = Array.prototype[Symbol.iterator]
    Array.prototype[Symbol.iterator] = function () { seen.push(...Array.from({ length: this.length }, (_, i) => String(this[i]))); return real.call(this) }
    const answer = (${fill.replace(/^\s*\/\/.*$/gm, '')})({ origin: 'https://bank.test', username: 'u', password: 'leak-me', auto: false })
    Array.prototype[Symbol.iterator] = real
    return answer + ':' + seen.includes('leak-me') })()`)
  check('скрипт заполнения не отдаёт пароль чужой странице', spy === 'origin:false', `${spy}`)
  const home = await inUi('location.href.length')
  await inSide(`location.href = 'data:text/html,<b>чужое</b>'`)
  await sleep(500)
  check('интерфейс нельзя увести на другую страницу', !!(await inSide(`!!document.getElementById('pw-add')`)) && home > 0)

  const stored = ['miniweb.db', 'miniweb.db-wal'].map((f) => join(data, f)).filter(existsSync).map((f) => readFileSync(f)).reduce((a, b) => Buffer.concat([a, b]))
  check('в базе нет открытых паролей', !stored.includes(SECRET) && !stored.includes('other-pw') && !stored.includes('master-1') && stored.includes('bank.test'))
  await inSide(`document.getElementById('pw-export').click()`)
  await clickSide('#pw-export')
  if (await until(() => has('#pw-master'), 1500)) await unlock('master-1')
  const csv = join(data, 'miniweb-passwords.csv')
  check('выгрузка паролей в файл', await until(async () => existsSync(csv) && readFileSync(csv, 'utf8').includes(SECRET)), await status())
  rmSync(csv, { force: true })
  await inSide(`(() => { const x = document.querySelector('.login .del'); x.click() })()`)
  check('удаление со второго нажатия', (await inSide(`document.querySelectorAll('.login').length`)) === 2)
  await inSide(`document.querySelector('.login .del').click()`)
  check('запись удалена', await until(async () => (await inSide(`document.querySelectorAll('.login').length`)) === 1))
  await send('panel')

  // Сохранение после входа и подстановка без нажатия: отдельный сайт (другое имя того же сервера).
  const site2 = `http://localhost:${port}/login`
  const other2 = () => targets().then((l) => l.find((t) => t.url === site2))
  const offer = () => inUi(`document.querySelector('.offer > span')?.textContent ?? ''`)
  const open2 = async () => {
    await send('navigate', { text: `${base}/b` })
    await until(async () => !!(await site('/b')))
    await send('navigate', { text: site2 })
    await until(async () => (await evaluate(await other2(), `!!document.getElementById('p')`)))
    await sleep(800)
  }
  const inputs = async () => evaluate(await other2(), `document.getElementById('u').value + ',' + document.getElementById('p').value`)
  const signIn = async (user, password) => evaluate(await other2(), `(() => { u.value = '${user}'; p.value = '${password}'; document.querySelector('form').requestSubmit() })()`)
  await open2()
  await signIn('kate', 'pass-one')
  check('после входа предлагается сохранить', await until(async () => (await offer()) === `Сохранить пароль kate на http://localhost:${port}?`), await offer())
  await inUi(`document.querySelector('.offer .yes').click()`)
  check('сохранено: ключ на сайте', await until(async () => (await keys()) === '1' && (await offer()) === ''), await keys())
  await open2()
  check('без настройки само не подставляется', (await inputs()) === ',', await inputs())
  await send('set', { key: 'autofill', value: 'on' })
  await open2()
  check('с настройкой подставляется само', await until(async () => (await inputs()) === 'kate,pass-one'), await inputs())
  await signIn('kate', 'pass-one')
  await sleep(800)
  check('тот же пароль заново не предлагается', (await offer()) === '')
  await signIn('kate', 'pass-two')
  check('новый пароль предлагается обновить', await until(async () => (await offer()) === `Обновить пароль kate на http://localhost:${port}?`), await offer())
  await inUi(`document.querySelector('.offer .later').click()`)
  await send('panel', { kind: 'passwords' })
  await choose('#pw-autofill', 'off')
  await open2()
  check('выключено для сайта: не подставляется', (await inputs()) === ',', await inputs())
  await choose('#pw-autofill', '')
  await pw({ cmd: 'pwAdd', url: `http://localhost:${port}`, username: 'second', password: 'x1' })
  await until(async () => (await keys()) === '2')
  await open2()
  check('записей две: само не подставляется', (await inputs()) === ',', await inputs())
  await signIn('third', 'y1')
  await until(async () => (await offer()) !== '')
  await inUi(`document.querySelector('.offer .never').click()`)
  await until(async () => (await offer()) === '')
  await signIn('fourth', 'y2')
  await sleep(800)
  check('«никогда»: больше не спрашивает', (await offer()) === '', await offer())
  // Защита мастер-паролем для сайта (как для почты).
  await inSide(`(() => { const b = [...document.querySelectorAll('.login')].find(l => l.textContent.includes('second')).querySelector('.del'); b.click() })()`)
  await inSide(`[...document.querySelectorAll('.login')].find(l => l.textContent.includes('second')).querySelector('.del').click()`)
  await until(async () => (await keys()) === '1')
  if (await has('#pw-lock-now')) await inSide(`document.getElementById('pw-lock-now').click()`)
  await inSide(`document.getElementById('pw-lock').click()`)
  check('защита сайта спрашивает мастер-пароль', await until(() => has('#pw-master')))
  await unlock('master-1')
  check('сайт под мастер-паролем', await until(async () => (await status()).includes('теперь под мастер-паролем') && (await inSide(`!!document.querySelector('.login .ic-lock')`))), await status())
  await inSide(`document.getElementById('pw-lock-now').click()`)
  await open2()
  check('защищённый сам не подставляется', (await inputs()) === ',', await inputs())
  await inSide(`document.querySelector('.login .fill').click()`)
  check('заполнение спрашивает мастер-пароль', (await until(() => has('#pw-master'))) && (await inputs()) === ',')
  await unlock('не тот')
  await sleep(800)
  check('с неверным поля пустые', (await inputs()) === ',')
  await unlock('master-1')
  check('с верным заполняется', await until(async () => (await inputs()) === 'kate,pass-one'), await inputs())
  await signIn('kate', 'pass-one')
  await sleep(800)
  await inSide(`document.getElementById('pw-lock-now').click()`)
  await signIn('kate', 'pass-three')
  await sleep(800)
  check('запертую запись при входе не переспрашивает', (await offer()) === '', await offer())
  await inSide(`document.getElementById('pw-lock').click()`)
  await until(() => has('#pw-master'))
  await unlock('master-1')
  await until(async () => (await status()).includes('снята'))
  await inSide(`document.getElementById('pw-lock-now').click()`)
  await open2()
  check('после снятия защиты снова без мастер-пароля', await until(async () => (await inputs()) === 'kate,pass-one'), await inputs())
  await send('set', { key: 'autofill', value: 'off' })
  await send('panel')
  await quit()

  // Изменить вид и темы.
  await start()
  const ids = () => inUi(`[...document.querySelectorAll('.bar .handle')].map(h => h.dataset.tool + (h.parentElement.classList.contains('hidden') ? '-' : '')).join()`)
  const colour = () => inUi(`getComputedStyle(document.documentElement).getPropertyValue('--surface').trim()`)
  const carry = (id, onto) => inUi(`(() => { const h = document.querySelector('[data-tool="${id}"]'); h.setPointerCapture = () => {};
    const from = h.getBoundingClientRect(), to = document.querySelector('[data-tool="${onto ?? id}"]').getBoundingClientRect()
    const fire = (type, x) => h.dispatchEvent(new PointerEvent(type, { bubbles: true, button: 0, clientX: x, clientY: from.top + from.height / 2, pointerId: 1 }))
    fire('pointerdown', from.left + 3); ${onto ? "fire('pointermove', to.left + 2);" : ''} fire('pointerup', ${onto ? 'to.left + 2' : 'from.left + 3'}) })()`)
  await send('viewEdit', { on: true })
  check('режим «Изменить вид»', await until(async () => (await ids()).startsWith('back,forward')), await ids())
  await carry('star', 'back')
  check('кнопка перетаскивается', await until(async () => (await ids()).startsWith('star,back')), await ids())
  await carry('history')
  await sleep(500)
  check('простой щелчок кнопку не прячет', !(await ids()).includes('history-'), await ids())
  await inUi(`document.querySelector('[data-badge="history"]').click()`)
  check('крестик прячет кнопку', await until(async () => (await ids()).includes('history-')), await ids())
  await carry('settings')
  check('настройки спрятать нельзя', !(await ids()).includes('settings-'))
  await send('panel', { kind: 'settings' })
  await until(() => inSide(`!!document.getElementById('view-all')`))
  await send('panel')
  check('закрытие настроек заканчивает изменение вида', await until(async () => !(await inUi(`!!document.querySelector('.handle')`))))
  check('вне режима спрятанной нет', await until(async () => !(await inUi(`!!document.querySelector('.past')`)) && !(await inUi(`!!document.querySelector('.handle')`))))
  await send('panel', { kind: 'settings' })
  await until(() => inSide(`!!document.getElementById('palette')`))
  check('в списке все двенадцать тем дизайнера, по стилям', await until(async () => (await inSide(`[...document.querySelectorAll('#palette optgroup')].map(g => g.label + ':' + g.children.length).join()`)) === 'Строгие:4,Мягкие:4,Собранные:4'))
  await choose('#palette', 'indigo')
  check('тема из добавленных применяется', await until(async () => ['#f3f4f9', '#242736'].includes(await colour())), await colour())
  // «Стекло и анимации»: сначала ни одного эффекта.
  const fx = (where) => where(`[document.documentElement.dataset.effects ?? '', getComputedStyle(document.body).backgroundImage.startsWith('radial'), document.documentElement.style.getPropertyValue('--glass')].join()`)
  check('эффекты сначала выключены', (await fx(inUi)) === ',false,' && (await fx(inSide)) === ',false,' && !(await inSide(`!!document.getElementById('glass')`)), `${await fx(inUi)} ${await fx(inSide)}`)
  await clickSide('#effects')
  check('включаются сразу в обоих окнах', await until(async () => (await fx(inUi)) === 'on,true,0.65' && (await fx(inSide)) === 'on,true,0.65'), `${await fx(inUi)} ${await fx(inSide)}`)
  await choose('#glass', '90')
  await clickSide('#speed [data-choice="fast"]')
  check('сила стекла и скорость применяются', await until(async () => (await fx(inUi)) === 'on,true,0.9' && (await inUi(`document.documentElement.style.getPropertyValue('--speed')`)) === '0.6'), await fx(inUi))
  await clickSide('#effects')
  check('выключили — от эффектов не осталось ничего', await until(async () => (await fx(inUi)) === ',false,' && (await inUi(`document.documentElement.getAttribute('style') ?? ''`)) === ''), await fx(inUi))
  // Три стиля: переключаются сразу, высота окна браузера не меняется.
  const shape = () => inUi(`(() => { const t = document.querySelector('.tab.active'), c = getComputedStyle(t); return [document.documentElement.dataset.style ?? '', parseFloat(c.borderTopLeftRadius) > 0, parseFloat(c.borderBottomLeftRadius) > 0, getComputedStyle(t, '::after').height === '2px', document.querySelector('.bar').offsetTop + document.querySelector('.bar').offsetHeight].join() })()`)
  const strictShape = await shape()
  const bottom = +strictShape.split(',')[4]
  check('стиль по умолчанию — строгий', strictShape.startsWith(',true,false,false,'), strictShape)
  const drawn = () => inUi(`(i => i.getAttribute('class') + ' ' + getComputedStyle(i).strokeWidth + ' ' + i.innerHTML.length)(document.querySelector('.bar .ic-back'))`)
  const thin = await drawn()
  check('значки сначала тонкие', thin.startsWith('i i-strict ic-back 1.6px'), thin)
  await clickSide('#icon-set [data-choice="arch"]')
  check('набор «Чертёж» меняет и рисунок', await until(async () => (await drawn()).startsWith('i i-arch ic-back 1.35px') && (await drawn()).split(' ').pop() !== thin.split(' ').pop()), await drawn())
  await clickSide('#icon-set [data-choice="strict"]')
  await until(async () => (await drawn()) === thin)
  await clickSide('#style [data-choice="soft"]')
  check('стиль ставит свой набор значков', await until(async () => (await drawn()).startsWith('i i-soft ic-back 2px')), await drawn())
  check('мягкий: вкладки островками', await until(async () => { const s = (await shape()).split(','); return s.slice(0, 4).join() === 'soft,true,true,false' && Math.abs(+s[4] - bottom) <= 3 }), await shape())
  await clickSide('#style [data-choice="arch"]')
  check('собранный: прямые с чертой под открытой', await until(async () => (await shape()) === `arch,false,false,true,${bottom}`), await shape())
  await clickSide('#style [data-choice="strict"]')
  check('и обратно строгий', await until(async () => (await shape()) === strictShape), await shape())
  check('и значки вернулись', (await drawn()) === thin, await drawn())
  check('знаков вместо значков на панели не осталось', (await inUi(`[...document.querySelectorAll('.bar button, .tabs button.x, .window button')].every(b => b.querySelector('svg.i') || b.textContent.trim().length > 1)`)) === true)
  await choose('#palette', 'warm')
  check('тема меняет цвета', await until(async () => ['#f6f1e8', '#2f2720'].includes(await colour())), await colour())
  const pack = (text) => JSON.stringify({ name: 'Проверка', light: { frame: '#ffffff', surface: '#fefefe', field: '#ffffff', border: '#000000', text, warning: '#6b3a00', danger: '#8b0000' }, dark: { frame: '#000000', surface: '#010101', field: '#000000', border: '#ffffff', text: '#ffffff', warning: '#ffd060', danger: '#ff9a90' } })
  await inSide(`chrome.webview.postMessage(${JSON.stringify({ cmd: 'themeImport', text: pack('#eeeeee') })})`)
  check('нечитаемая тема не принимается', await until(async () => (await inSide(`document.getElementById('theme-status')?.textContent ?? ''`)).includes('Плохо читается')) && ['#f6f1e8', '#2f2720'].includes(await colour()))
  await inSide(`chrome.webview.postMessage(${JSON.stringify({ cmd: 'themeImport', text: pack('#000000') })})`)
  check('тема из файла применяется', await until(async () => ['#fefefe', '#010101'].includes(await colour())), await colour())
  await send('panel')
  await send('set', { key: 'bar', value: 'bottom' })
  check('панель снизу', await until(async () => inUi(`document.querySelector('.bar').getBoundingClientRect().top > innerHeight / 2`)))
  await quit()
  await start()
  check('вид переживает перезапуск: кнопки, тема, панель снизу', await until(async () => ['#fefefe', '#010101'].includes(await colour()) && !(await inUi(`!!document.querySelector('.past')`)) && inUi(`!!document.querySelector('.bar.bottom')`)))
  await quit()
  await start('--safe')
  check('безопасный запуск: всё обычное', await until(async () => !(await inUi(`!!document.querySelector('.bar.bottom')`)) && (await inUi(`!!document.querySelector('.past')`))))
  await quit()
  await start()
  await send('lookReset')
  check('«Вернуть как было»', await until(async () => (await inUi(`!!document.querySelector('.past')`)) && !(await inUi(`!!document.querySelector('.bar.bottom')`)) && ['#f5f6f8', '#282b30'].includes(await colour())), await colour())
  await quit()

  // Порядок вкладок, действия из их меню, папка загрузок. Отдельный профиль: другим проверкам не мешаем.
  await start(`--data-dir=${join(data, 'tabs')}`)
  await send('navigate', { text: `${base}/a` })
  await until(async () => (await activeTitle()) === 'A')
  await send('new')
  await send('navigate', { text: `${base}/b` })
  await until(async () => (await activeTitle()) === 'B')
  const tabIds = () => inUi(`[...document.querySelectorAll('.tab')].map(t => +t.dataset.tab)`)
  const [first, last] = [(await tabIds())[0], (await tabIds()).at(-1)]
  await send('moveTab', { id: last, to: 0 })
  check('вкладка переставляется', await until(async () => (await titles()).startsWith('B,A')), await titles())
  // Мышью: тащим первую за середину последней; пока несём, под мышью едет копия.
  const dragTab = (stage) => inUi(`(() => { const tabs = [...document.querySelectorAll('.tab')]; const name = tabs[0].querySelector('.name'); const a = name.getBoundingClientRect(), b = tabs.at(-1).getBoundingClientRect()
    const fire = (el, type, x) => el.dispatchEvent(new PointerEvent(type, { bubbles: true, button: 0, buttons: 1, clientX: x, clientY: a.top + 5, pointerId: 1 }))
    ${stage === 'take' ? "fire(name, 'pointerdown', a.left + 5); fire(window, 'pointermove', b.right - 5)" : "fire(window, 'pointerup', 0)"} })()`)
  await dragTab('take')
  check('несомая вкладка видна под мышью', await until(() => inUi(`!!document.querySelector('.ghost') && document.querySelector('.ghost').textContent.includes('B')`)))
  await dragTab('put')
  check('перетаскивание меняет порядок', await until(async () => (await titles()).startsWith('A,B') && !(await inUi(`!!document.querySelector('.ghost')`))), await titles())
  await send('moveTab', { id: last, to: 0 })
  await until(async () => (await titles()).startsWith('B,A'))
  await send('tabAction', { id: last, action: 'duplicate' })
  check('дублирование встаёт рядом', await until(async () => (await titles()).startsWith('B,B,A')), await titles())
  await send('tabAction', { id: first, action: 'others' })
  check('закрыть остальные', await until(async () => (await titles()) === 'A'), await titles())
  await send('tabAction', { id: first, action: 'reopen' })
  check('вернуть закрытую из меню', await until(async () => (await state()).tabs.length === 2))
  await send('tabAction', { id: first, action: 'right' })
  check('закрыть следующие', await until(async () => (await state()).tabs.length >= 1 && (await titles()).endsWith('A')), await titles())
  // Адрес, мелькнувший внутри страницы, в историю не идёт.
  await send('activate', { id: first })
  await evaluate(await site('/a'), `history.replaceState(null, '', '/a?step=1'); setTimeout(() => history.replaceState(null, '', '/a?step=2'), 500)`)
  await sleep(6000)
  await send('panel', { kind: 'history' })
  await sleep(800)
  const past = await until(() => inSide(`new Promise(ok => { const h = (e) => { if (e.data.reply === 'history') { chrome.webview.removeEventListener('message', h); ok(e.data.items.map(i => i.url).join(' ')) } }; chrome.webview.addEventListener('message', h); chrome.webview.postMessage({ cmd: 'libList', text: '' }) })`))
  check('в истории только устоявшийся адрес', past.includes('step=2') && !past.includes('step=1'), past)
  await send('panel')
  await send('navigate', { text: `${base}/iconic` })
  check('значок виден на вкладке', await until(() => inUi(`!!document.querySelector('.tab.active img')?.src.startsWith('data:image/png')`)))
  await send('new')
  check('и не пропадает при следующих обновлениях', await until(async () => (await state()).tabs.length === 3 && inUi(`!!document.querySelector('.tab img')`)))
  await send('panel', { kind: 'tabs' })
  check('значок есть и в боковом списке вкладок', await until(() => inSide(`!!document.querySelector('img')?.src.startsWith('data:image/png')`)))
  await send('panel')
  await send('panel', { kind: 'settings' })
  const dir = join(data, 'loads')
  mkdirSync(dir, { recursive: true })
  await until(() => inSide(`!!document.getElementById('download-dir')`))
  await inSide(`chrome.webview.postMessage(${JSON.stringify({ cmd: 'downloadDir', path: dir })})`)
  check('папка загрузок меняется', await until(async () => (await inSide(`document.getElementById('download-dir').textContent`)).toLowerCase() === dir.toLowerCase()))
  await quit()

  // Синхронизация: два «компьютера» с общей папкой.
  const shared = mkdtempSync(join(tmpdir(), 'miniweb-e2e-sync-'))
  const second = `--data-dir=${join(data, 'second')}`
  const text = (id) => inSide(`document.getElementById('${id}')?.textContent.trim() ?? ''`)
  const openSettings = async () => {
    if (!(await inSide(`!!document.getElementById('sync-status') || !!document.getElementById('sync-dir') || !!document.getElementById('sync-now')`).catch(() => false))) await send('panel', { kind: 'settings' })
    return until(() => inSide(`!!document.querySelector('#sync-dir, #sync-now')`))
  }
  // Список избранного так, как его получает панель.
  const marks = async () => {
    await send('panel')
    await sleep(300)
    await send('panel', { kind: 'bookmarks' })
    return until(() => inSide(`new Promise(ok => { const h = (e) => { if (e.data.reply === 'bookmarks') { chrome.webview.removeEventListener('message', h); ok(e.data.items) } }; chrome.webview.addEventListener('message', h); chrome.webview.postMessage({ cmd: 'libList' }) })`))
  }
  const marked = async () => (await marks()).some((b) => b.url === `${base}/a`)
  const join2 = async (key) => inSide(`chrome.webview.postMessage(${JSON.stringify({ cmd: 'syncJoin', dir: shared, key })})`)
  const sidePost = (message) => inSide(`chrome.webview.postMessage(${JSON.stringify(message)})`)
  // Когда есть свои пароли, спрашивают мастер-пароль; после ввода панель возвращается в настройки.
  const confirm = async () => {
    if (!(await until(() => inSide(`!!document.getElementById('pw-master')`), 2500))) return
    await inSide(`(() => { for (const id of ['pw-master', 'pw-repeat']) { const e = document.getElementById(id); if (e) { e.value = 'master-1'; e.dispatchEvent(new Event('input', { bubbles: true })) } } })()`)
    await clickSide('#pw-unlock')
    await until(() => inSide(`!!document.querySelector('#sync-dir, #sync-now')`))
  }

  await start(`--data-dir=${join(data, 'first')}`)
  await send('navigate', { text: `${base}/a` })
  await until(async () => (await activeTitle()) === 'A')
  await send('bookmark')
  await send('pin')
  await send('set', { key: 'theme', value: 'dark' })
  await send('panel', { kind: 'passwords' })
  await until(() => inSide(`!!document.querySelector('form')`))
  await inSide(`chrome.webview.postMessage(${JSON.stringify({ cmd: 'pwAdd', url: 'https://sync.test', username: 'me', password: 'sync-secret-pw' })})`)
  await sidePost({ cmd: 'pwAdd', url: base, username: 'locked-user', password: 'locked-secret-pw' })
  await sleep(500)
  await send('panel')
  await openSettings()
  await inSide(`chrome.webview.postMessage(${JSON.stringify({ cmd: 'syncCreate', dir: shared })})`)
  check('с паролями ключ дают только хозяину', await until(() => inSide(`!!document.getElementById('pw-master')`)))
  await inSide(`(() => { const put = (id, v) => { const e = document.getElementById(id); if (e) { e.value = v; e.dispatchEvent(new Event('input', { bubbles: true })) } }; put('pw-master', 'master-1'); put('pw-repeat', 'master-1') })()`)
  await clickSide('#pw-unlock')
  const key = await until(async () => (await text('sync-code')))
  check('ключ показан после подтверждения', /^([A-Z2-7]{4}-){6}[A-Z2-7]{2}$/.test(key), key)
  const files = () => readdirSync(join(shared, 'miniweb')).filter((f) => f.endsWith('.sync'))
  check('в папке появился файл', await until(async () => files().length === 1))
  const raw = readFileSync(join(shared, 'miniweb', files()[0]))
  check('в файле нет открытых данных', raw.subarray(0, 4).toString() === 'MWS1' && !raw.includes('sync-secret-pw') && !raw.includes('sync.test') && !raw.includes(base))
  // Пароль сайта берут под мастер-пароль: из файла в папке он должен уйти сразу.
  const written = () => readFileSync(join(shared, 'miniweb', files()[0]))
  const unlocked = written()
  await send('panel')
  await send('panel', { kind: 'passwords' })
  await until(() => inSide(`!!document.getElementById('pw-lock')`))
  await sidePost({ cmd: 'pwProtect', on: true })
  await confirm()
  check('пароль под мастер-паролем убран из синхронизации', await until(async () => (await inSide(`document.getElementById('pw-status')?.textContent ?? ''`)).includes('убраны')))
  check('и файл в папке сразу переписан', await until(async () => !written().equals(unlocked) && written().length < unlocked.length), `${unlocked.length} ${written().length}`)
  await quit()

  await start(second)
  // У второго свой пароль той же записи: при подключении не должен пропасть.
  await send('panel', { kind: 'passwords' })
  await until(() => inSide(`!!document.querySelector('form')`))
  await sidePost({ cmd: 'pwAdd', url: 'https://sync.test', username: 'me', password: 'second-own-pw' })
  await sleep(500)
  await send('panel')
  await until(async () => !(await side()))
  await openSettings()
  await join2('AAAA-AAAA-AAAA-AAAA-AAAA-AAAA-AA')
  await confirm()
  check('чужой ключ не принимается', await until(async () => (await text('sync-status')).includes('не подходит')), await text('sync-status'))
  await join2(key)
  await confirm()
  check('второй компьютер подключился', await until(async () => files().length === 2), await text('sync-status'))
  check('ссылка приехала', await until(marked))
  check('плитка быстрого доступа приехала', await until(() => inUi(`[...document.querySelectorAll('.dial [data-dial]')].some(t => t.dataset.dial === '${base}/a')`)))
  await send('panel')
  await send('panel', { kind: 'passwords' })
  const list = () => inSide(`document.body.innerText`)
  check('пароль приехал', await until(async () => (await list()).includes('sync.test')))
  check('свой другой пароль той же записи не пропал', await until(async () => (await list()).includes('(второй пароль)')), await list())
  check('пароль под мастер-паролем не приехал', !(await list()).includes('locked-user'), await list())
  await send('panel')
  await openSettings()
  check('настройка приехала', await until(() => inSide(`document.querySelectorAll('input[name=theme]')[2].checked`)))
  // Убираем ссылку на втором — на первом она должна пропасть и не вернуться.
  const doomed = (await marks()).find((b) => b.url === `${base}/a`)?.id
  await inSide(`chrome.webview.postMessage({ cmd: 'libDelete', id: ${doomed} })`)
  const removed = await until(async () => !(await marked()))
  check('ссылка убрана на втором', removed)
  await quit()

  await start(`--data-dir=${join(data, 'first')}`)
  await openSettings()
  await clickSide('#sync-now')
  await sleep(1500)
  check('удаление дошло до первого', await until(async () => !(await marked())), `${await openSettings()} ${await text('sync-status')} ${readdirSync(join(shared, 'miniweb')).join()}`)
  await send('panel')
  // Выключенный модуль паролей не отменяет вопрос о том, кто спрашивает ключ.
  await send('set', { key: 'mod_passwords', value: 'off' })
  await openSettings()
  await sidePost({ cmd: 'syncShowKey' })
  check('без модуля паролей ключ не показывают', (await until(async () => (await text('sync-status')).includes('выключен'))) && (await text('sync-code')) === '', `${await text('sync-status')} ${await text('sync-code')}`)
  await send('set', { key: 'mod_passwords', value: 'on' })
  await clickSide('#sync-off')
  check('отключение', await until(() => inSide(`!!document.getElementById('sync-dir')`)))
  await join2(key)
  await confirm()
  check('повторное подключение продолжает тот же файл', (await until(async () => (await text('sync-status')).startsWith('Синхронизировано'), 20000)) && files().length === 2, `${await text('sync-status')} ${files().length}`)
  await clickSide('#sync-off')
  await until(() => inSide(`!!document.getElementById('sync-dir')`))
  await quit()
  rmSync(shared, { recursive: true, force: true })

  // Синхронизация истории: очистка на одном доходит до другого, старое не возвращается.
  const trail = mkdtempSync(join(tmpdir(), 'miniweb-e2e-past-'))
  const computer = (name) => `--data-dir=${join(data, name)}`
  const past2 = async () => {
    await send('panel')
    await sleep(300)
    await send('panel', { kind: 'history' })
    const list = await until(() => inSide(`new Promise(ok => { const h = (e) => { if (e.data.reply === 'history') { chrome.webview.removeEventListener('message', h); ok(' ' + e.data.items.map(i => i.url.replace('${base}', '')).sort().join(' ')) } }; chrome.webview.addEventListener('message', h); chrome.webview.postMessage({ cmd: 'libList', text: '' }) })`))
    await send('panel')
    return `${list}`.trim()
  }
  const syncNow = async () => {
    await openSettings()
    await clickSide('#sync-now')
    await sleep(2000)
    await send('panel')
  }
  const visitPage = async (path, title) => {
    await send('navigate', { text: `${base}${path}` })
    await until(async () => (await activeTitle()) === title)
  }
  // Последней остаётся пустая вкладка: после перезапуска она ничего не откроет и в историю не добавит.
  const leave = async () => {
    await send('new')
    await sleep(1500)
    await quit()
  }
  const historyFiles = () => (existsSync(join(trail, 'miniweb')) ? readdirSync(join(trail, 'miniweb')).filter((f) => f.endsWith('.history')) : [])

  await start(computer('past1'))
  await visitPage('/a', 'A')
  await visitPage('/b', 'B')
  await openSettings()
  await sidePost({ cmd: 'syncCreate', dir: trail })
  const trailKey = await until(async () => (await text('sync-code')))
  check('история уходит в свой файл', await until(async () => historyFiles().length === 1, 20000))
  const sealed = readFileSync(join(trail, 'miniweb', historyFiles()[0]))
  check('в файле истории нет открытых адресов', sealed.subarray(0, 4).toString() === 'MWH1' && !sealed.includes(base))
  await send('panel')
  await leave()

  await start(computer('past2'))
  await visitPage('/form', 'Form')
  await openSettings()
  await sidePost({ cmd: 'syncJoin', dir: trail, key: trailKey })
  await until(async () => historyFiles().length === 2, 20000)
  await send('panel')
  check('история приехала на второй, своя осталась', await until(async () => (await past2()) === '/a /b /form', 20000), await past2())
  await leave()

  await start(computer('past1'))
  await syncNow()
  check('история второго приехала на первый', await until(async () => (await past2()) === '/a /b /form', 20000), await past2())
  await send('panel', { kind: 'history' })
  await until(() => inSide(`!!document.querySelector('.visit')`))
  await inSide(`[...document.querySelectorAll('.visit')].find(v => v.querySelector('.row').title.endsWith('/b')).querySelector('.del').click()`)
  await clickSide('#yes')
  check('запись убрана на первом', await until(async () => (await past2()) === '/a /form'), await past2())
  await sleep(1500)
  await leave()

  await start(computer('past2'))
  await syncNow()
  check('убранная запись убрана и на втором', await until(async () => (await past2()) === '/a /form', 20000), await past2())
  await send('panel', { kind: 'history' })
  await clickSide('#clear-all')
  await clickSide('#yes')
  check('история очищена на втором', await until(async () => (await past2()) === ''), await past2())
  await sleep(1500)
  await leave()

  await start(computer('past1'))
  await syncNow()
  check('очистка всего дошла до первого', await until(async () => (await past2()) === '', 20000), await past2())
  await syncNow()
  check('и повторная сверка ничего не вернула', (await past2()) === '', await past2())
  await quit()
  rmSync(trail, { recursive: true, force: true })

  // «Запоминать место в видео».
  const filmDir = `--data-dir=${join(data, 'film')}`
  const player = async (js, gesture = false) => evaluate(await site('/film'), js, gesture)
  const where = () => player(`(v => v && v.readyState >= 1 ? [Math.round(v.currentTime), v.paused].join() : '')(document.getElementById('v'))`)
  const loaded = () => until(async () => (await player(`document.getElementById('v')?.readyState >= 1`)) === true)
  const watch = async (at) => {
    await loaded()
    await player(`(async () => { const v = document.getElementById('v'); v.currentTime = ${at}; await v.play(); await new Promise(ok => setTimeout(ok, 700)); v.pause() })()`, true)
    await sleep(500)
  }
  const elsewhere = async () => {
    await inUi(`document.querySelector('.tabs .groups .add').click()`)
    await until(async () => !(await site('/film')))
  }
  const comeBack = async () => {
    await inUi(`document.querySelectorAll('.groups .pick')[0].click()`)
    await until(async () => !!(await site('/film')))
    await loaded()
    await sleep(2500)
  }
  await start(filmDir)
  await ready(join(data, 'film'))
  await send('navigate', { text: `${base}/film` })
  await watch(40)
  await elsewhere()
  check('вкладка с видео выгружена', !(await site('/film')))
  await comeBack()
  check('без настройки место не запоминается', Number((await where()).split(',')[0]) < 20, await where())
  await send('set', { key: 'video_resume', value: 'on' })
  await watch(40)
  await elsewhere()
  await comeBack()
  check('после выгрузки видео на прежнем месте и на паузе', await until(async () => /^(3[6-9]|4[01]),true$/.test(await where())), await where())
  check('и звук странице потом вернули', await until(async () => (await player('window.__muted')) !== true, 25000))
  await sleep(2000)
  check('само не заиграло', (await where()).endsWith(',true'), await where())
  // Ещё восемь секунд после возврата браузер держит паузу сам; нажатие человека снимает это сразу.
  await sleep(8000)
  await watch(55)
  await quit()
  await start(filmDir)
  await loaded()
  check('и после перезапуска браузера', await until(async () => /^(5[1-6]),true$/.test(await where())), await where())
  await quit()

  // Справка: из настроек и из поиска, текст приходит вместе с ней.
  await start()
  await send('panel', { kind: 'settings' })
  check('справка открывается из настроек', await clickSide('#open-help'))
  const sections = () => inSide(`document.querySelectorAll('article section').length`)
  check('в справке все разделы и клавиши', await until(async () => (await sections()) > 10))
  const helpText = await inSide(`document.querySelector('article').innerText`)
  check('в тексте главное', ['Параллельный просмотр', 'Приватная вкладка', 'Ctrl+Shift+E', 'Два компьютера'].every((w) => helpText.includes(w)))
  await clickSide('#help-close')
  check('справка закрывается', await until(async () => !(await side())))
  await quit()

  // Избранное, поиск Ctrl+K, история, загрузки.
  await start()
  await send('navigate', { text: `${base}/a` })
  await until(async () => (await activeTitle()) === 'A')
  const texts = (css) => inSide(`[...document.querySelectorAll('${css}')].map(e => e.textContent).join('|')`)
  const enter = (css, value) => inSide(`(() => { const e = document.querySelector('${css}'); e.value = ${JSON.stringify(value)}; e.dispatchEvent(new Event('input', { bubbles: true })) })()`)
  const present = (css) => inSide(`!!document.querySelector('${css}')`)
  await inUi(`document.querySelector('.star').click()`)
  check('звёздочка добавляет и сразу спрашивает название и папку', (await until(() => present('#mark-folder'))) && (await until(async () => (await inUi(`!!document.querySelector('.star .ic-starOn')`)))))
  await enter('#mark-folder', 'Читать')
  await inSide(`document.getElementById('mark-save').click()`)
  check('сразу в свою папку', await until(async () => (await texts('summary')).includes('Читать (1)')), await texts('summary'))
  await enter('#folder-name', 'Пустая')
  await inSide(`document.getElementById('folder-add').click()`)
  check('пустая папка без ссылок', await until(async () => (await texts('summary')).includes('Пустая (0)')), await texts('summary'))
  await inSide(`[...document.querySelectorAll('details')].find(d => d.textContent.includes('Пустая')).querySelector('.here').click()`)
  check('открытую страницу можно положить в папку', await until(async () => (await texts('summary')).includes('Пустая (1)')), await texts('summary'))
  const html = '<DL><p><DT><H3>Работа</H3><DL><p><DT><A HREF="https://docs.test/report">Квартальный отчёт</A><DT><A HREF="javascript:alert(1)">злая</A></DL><p></DL>'
  await inSide(`chrome.webview.postMessage(${JSON.stringify({ cmd: 'libImport', text: html })})`)
  check('импорт HTML с папками', await until(async () => (await texts('#lib-status')) === 'Добавлено: 1, уже были: 0' && (await texts('summary')).includes('Работа')), `${await texts('#lib-status')} ${await texts('summary')}`)
  await inSide(`[...document.querySelectorAll('.mark')].find(m => m.textContent.includes('отчёт')).querySelector('.edit').click()`)
  await until(() => present('#mark-folder'))
  await enter('#mark-folder', 'Архив/2026')
  await inSide(`document.getElementById('mark-save').click()`)
  check('перенос в другую папку', await until(async () => (await texts('summary')).includes('Архив/2026')), await texts('summary'))
  // Перетаскивание мышью: из «Архив/2026» в «Читать».
  const pointer = (from, to) => inSide(`(() => { const row = [...document.querySelectorAll('.mark')].find(m => m.textContent.includes('${from}')).querySelector('.row');
    const target = [...document.querySelectorAll('details')].find(d => d.dataset.folder === '${to}').querySelector('summary');
    document.querySelectorAll('details').forEach(d => d.open = true); target.scrollIntoView({ block: 'center' });
    const r = target.getBoundingClientRect(), x = r.left + 20, y = r.top + r.height / 2;
    const fire = (el, type, x, y) => el.dispatchEvent(new PointerEvent(type, { bubbles: true, button: 0, clientX: x, clientY: y, pointerId: 1 }));
    fire(row, 'pointerdown', 0, 0); fire(window, 'pointermove', x, y); fire(window, 'pointerup', x, y) })()`)
  const inFolder = (name) => inSide(`[...document.querySelectorAll('details')].find(d => d.dataset.folder === '${name}')?.textContent ?? ''`)
  await pointer('отчёт', 'Читать')
  check('перетаскивание в папку', await until(async () => (await inFolder('Читать')).includes('отчёт')), await inFolder('Читать'))
  await inSide(`chrome.webview.postMessage(${JSON.stringify({ cmd: 'libImport', text: '<DL><DT><A HREF="https://github.com/x/y">Проект</A><DT><A HREF="http://www.docs.test/report/">Отчёт ещё раз</A></DL>' })})`)
  await until(() => present('#sort-open'))
  await inSide(`document.getElementById('sort-open').click()`)
  check('разбор сначала показывает, что куда', (await until(async () => (await texts('.target')).includes('Разработка'))) && (await inFolder('')).includes('Проект'), await texts('.target'))
  await inSide(`document.getElementById('sort-run').click()`)
  check('после согласия перекладывает', await until(async () => (await inFolder('Разработка')).includes('Проект')), await texts('summary'))
  await clickSide('#unsort')
  check('разбор отменяется', await until(async () => (await inFolder('')).includes('Проект') && !(await texts('summary')).includes('Разработка')), await texts('summary'))
  await inSide(`document.getElementById('similar-open').click()`)
  check('похожие ссылки находятся', await until(async () => (await inSide(`document.querySelectorAll('.group li').length`)) === 2), await texts('.group li'))
  await inSide(`[...document.querySelectorAll('.group li')].find(l => l.textContent.includes('ещё раз')).querySelector('.del').click()`)
  await clickSide('#yes')
  check('лишняя удаляется после вопроса', await until(() => present('#similar-none')), await texts('.group li'))
  await inSide(`document.getElementById('mark-export').click()`)
  const exported = join(data, 'miniweb-bookmarks.html')
  check('выгрузка избранного в файл', await until(async () => readFileSync(exported, 'utf8').includes('Квартальный отчёт')), await texts('#lib-status'))
  // Метки: задать, выбрать готовую нажатием, отобрать по ней, найти через Ctrl+K, выгрузить.
  const editMark = async (name) => {
    await inSide(`[...document.querySelectorAll('.mark')].find(m => m.textContent.includes('${name}')).querySelector('.edit').click()`)
    await until(() => present('#mark-tags'))
  }
  const rowsNow = () => texts('.mark .row span')
  const howMany = (css) => inSide(`document.querySelectorAll('${css}').length`)
  await editMark('отчёт')
  await enter('#mark-tags', 'Срочно ,, на  потом, срочно')
  await inSide(`document.getElementById('mark-save').click()`)
  check('метки сохраняются без повторов', await until(async () => (await texts('#tag-filter button')) === 'на потом|Срочно'), await texts('#tag-filter button'))
  await editMark('Проект')
  await inSide(`[...document.querySelectorAll('.editor .tags button')].find(b => b.textContent === 'Срочно').click()`)
  await inSide(`document.getElementById('mark-save').click()`)
  check('готовую метку ставят нажатием', await until(async () => (await inSide(`[...document.querySelectorAll('.mark')].filter(m => m.querySelector('small')?.textContent.includes('Срочно')).length`)) === 2), await rowsNow())
  await inSide(`[...document.querySelectorAll('#tag-filter button')].find(b => b.textContent === 'на потом').click()`)
  check('по метке видны только отмеченные', await until(async () => (await howMany('.mark')) === 1 && (await rowsNow()).includes('отчёт')), await rowsNow())
  await inSide(`document.querySelector('#tag-filter .on').click()`)
  check('повторное нажатие показывает всё', await until(async () => (await howMany('.mark')) > 1), await rowsNow())
  await inSide(`document.getElementById('mark-export').click()`)
  check('метки попадают в выгрузку', await until(async () => readdirSync(data).filter((f) => f.startsWith('miniweb-bookmarks')).some((f) => readFileSync(join(data, f), 'utf8').includes('TAGS="Срочно,на потом"'))))
  await send('panel', { kind: 'search' })
  await until(() => present('#find'))
  await enter('#find', 'потом')
  check('Ctrl+K находит по метке', await until(async () => (await texts('li .row span')).includes('отчёт')), await texts('li .row span'))
  await send('panel', { kind: 'bookmarks' })
  await until(() => present('#mark-export'))
  // Выключенный модуль: ни кнопки, ни записи, ни панели.
  await send('set', { key: 'mod_history', value: 'off' })
  check('кнопка выключенного модуля пропадает', await until(async () => !(await inUi(`!!document.querySelector('.past')`))))
  await send('navigate', { text: `${base}/form` })
  await until(async () => (await activeTitle()) === 'Form')
  await send('panel', { kind: 'history' })
  await sleep(500)
  check('панель выключенного не открывается', !(await inSide(`!!document.getElementById('past')`)))
  await send('set', { key: 'mod_history', value: 'on' })
  await send('panel', { kind: 'history' })
  await until(() => inSide(`!!document.querySelector('.visit')`))
  check('выключенная история ничего не записала', !(await texts('.visit .row span')).includes('Form'), await texts('.visit .row span'))
  await send('panel', { kind: 'search' })
  await until(() => inSide(`!!document.getElementById('find')`))
  const found = () => texts('.row span')
  await enter('#find', 'jnxtn') // «отчет» в английской раскладке
  check('поиск в чужой раскладке', await until(async () => (await found()).includes('Квартальный отчёт')), await found())
  await enter('#find', 'квортальный')
  check('поиск с опечаткой', await until(async () => (await found()).includes('Квартальный отчёт')), await found())
  await enter('#find', 'справк')
  check('справка находится поиском', await until(async () => (await found()).startsWith('Справка')), await found())
  await enter('#find', 'настро')
  check('команды находятся', await until(async () => (await found()).startsWith('Настройки')), await found())
  await inSide(`document.getElementById('find').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }))`)
  check('Enter выполняет команду', await until(() => inSide(`!!document.getElementById('level')`)))
  await send('navigate', { text: `${base}/b` })
  await until(async () => (await activeTitle()) === 'B')
  await send('panel', { kind: 'history' })
  check('история: свежие сверху', await until(async () => (await texts('.visit .row span')).startsWith('B')), await texts('.visit .row span'))
  await enter('#past', 'b')
  await until(async () => !(await texts('.visit .row span')).includes('|A'))
  await enter('#past', '')
  await until(async () => (await texts('.visit .row span')).includes('|'))
  await inSide(`document.getElementById('clear-all').click()`)
  check('перед удалением истории спрашивают', (await until(() => present('#yes'))) && (await texts('.visit .row span')) !== '')
  await inSide(`document.getElementById('no').click()`)
  await sleep(300)
  check('«Отмена» ничего не стирает', !(await present('#yes')) && (await texts('.visit .row span')) !== '')
  await inSide(`document.getElementById('clear-all').click()`)
  await until(() => present('#yes'))
  await inSide(`document.getElementById('yes').click()`)
  check('после подтверждения стирается', await until(async () => (await texts('.visit .row span')) === ''), await texts('.visit .row span'))
  await send('navigate', { text: `${base}/file.bin` })
  await send('panel', { kind: 'downloads' })
  check('загрузка в списке', await until(async () => (await texts('.load span')).includes('miniweb-e2e-file'), 15000), await texts('.load span'))
  check('и отмечена законченной', await until(async () => (await inSide(`!!document.querySelector('.load [title="Показать в папке"]')`))), await texts('.load small'))
  const file = join(homedir(), 'Downloads', 'miniweb-e2e-file.bin')
  if (existsSync(file)) rmSync(file)
  // Отмена идущей загрузки.
  await send('new')
  await send('navigate', { text: `${base}/slow.bin` })
  check('виден ход большой загрузки', await until(async () => /из 30/.test(await texts('.load small')), 15000), await texts('.load small'))
  await clickSide('.load .cancel')
  check('загрузка отменяется', await until(async () => (await texts('.load small')).includes('не скачано')), await texts('.load small'))
  await send('panel')
  const asked = hits['/slow.bin']
  const address = async () => (await state()).address
  check('адрес файла не остаётся в строке вкладки', await until(async () => !(await address()).includes('slow.bin')), await address())
  await sleep(1500)
  await quit()
  await start()
  await sleep(3000)
  check('после перезапуска файл не качается снова', hits['/slow.bin'] === asked, `${asked} ${hits['/slow.bin']}`)
  rmSync(join(homedir(), 'Downloads', 'miniweb-e2e-slow.bin'), { force: true })
  // Убираем добавленную вкладку: дальше считают по номерам.
  await inUi(`document.querySelector('.tab.active .x')?.click()`)
  await sleep(1500)
  await quit()

  // Ссылки средней и правой кнопкой, меню страницы.
  await start(`--data-dir=${join(data, 'links')}`)
  await ready(join(data, 'links'))
  await send('navigate', { text: `${base}/links` })
  await until(async () => (await activeTitle()) === 'Links')
  const links = async () => site('/links')
  await press(await links(), 'middle', 50, 25)
  check('средняя кнопка открывает вкладку в фоне', await until(async () => (await titles()) === 'Links,A' && (await activeTitle()) === 'Links'), `${await titles()} ${await activeTitle()}`)
  const menu = async (y) => {
    await evaluate(await links(), 'window.__menu = null')
    await press(await links(), 'right', 50, y)
    return (await until(async () => (await evaluate(await links(), 'window.__menu'))?.join())) || ''
  }
  let items = await menu(225)
  check('ссылку сайта на файл компьютера своим пунктом не открываем', items.includes('copyLinkLocation') && items.includes('openLinkInNewWindow'), items)
  items = await menu(65)
  check('в меню ссылки — «в новой вкладке» вместо «в новом окне»', !items.includes('openLinkInNewWindow') && items.includes('copyLinkLocation'), items)
  check('пункт открывает вкладку в фоне', await until(async () => (await titles()).split(',').length === 3 && (await titles()).includes('B') && (await activeTitle()) === 'Links'), await titles())
  items = await menu(105)
  check('в меню картинки есть «сохранить» и «копировать»', items.includes('saveImageAs') && items.includes('copyImage'), items)
  items = await menu(145)
  check('в поле ввода есть «вставить»', items.includes('paste'), items)
  items = await menu(185)
  check('на пустом месте есть «назад», «обновить», «печать»', ['back', 'reload', 'print'].every((n) => items.includes(n)), items)
  await evaluate(await links(), `(() => { const p = document.createElement('p'); p.textContent = 'выделенный текст'; p.style.cssText = 'position:fixed;left:0;top:250px;margin:0;font-size:30px'
    document.body.append(p); getSelection().selectAllChildren(p); window.__labels = null })()`)
  await menu(265)
  const labels = (await evaluate(await links(), 'window.__labels'))?.join() ?? ''
  check('у выделенного текста есть поиск и перевод', ['Найти в Google', 'Перевести на русский', 'Перевести на украинский'].every((n) => labels.includes(n)), labels)
  await quit()

  // Разрешения сайтов: вопрос в нашей панели, ответ запоминается на сайт.
  const perms = join(data, 'perms')
  await start(`--data-dir=${perms}`)
  await ready(perms)
  const open3 = async () => {
    await send('navigate', { text: `${base}/perm` })
    await until(async () => (await evaluate(await site('/perm'), 'document.readyState')) === 'complete')
  }
  const onPage = async (js) => evaluate(await site('/perm'), js)
  const question = () => inUi(`document.querySelector('.ask > span')?.textContent ?? ''`)
  const answer = (which) => until(() => inUi(`(e => e && !e.disabled && (e.click(), true))(document.querySelector('.ask .${which}'))`))
  const notify = () => onPage(`window.answer = ''; Notification.requestPermission().then(r => window.answer = r); 1`)
  const rows = () => inSide(`[...document.querySelectorAll('#permissions li span')].map(e => e.textContent).join('|')`)
  const settings = async () => {
    await send('panel', { kind: 'settings' })
    await until(() => inSide(`!!document.getElementById('permissions')`))
  }
  await open3()
  await notify()
  check('сайт просит уведомления: вопрос в нашей панели', await until(async () => (await question()).includes('127.0.0.1') && (await question()).includes('уведомления')), `${await question()} ${await onPage('window.answer + " " + Notification.permission + " " + document.visibilityState')}`)
  await answer('later')
  check('«не сейчас» отказывает', await until(async () => (await onPage('window.answer')) !== '' && !(await question())), await onPage('window.answer'))
  await notify()
  check('и ничего не запоминает: спросят снова', await until(async () => (await question()).includes('уведомления')), await question())
  check('сразу после появления вопроса «Разрешить» не нажимается', (await inUi(`document.querySelector('.ask .yes').disabled`)) === true)
  await answer('yes')
  check('разрешение дошло до страницы', await until(async () => (await onPage('window.answer')) === 'granted'), await onPage('window.answer'))
  await onPage(`window.geo = ''; navigator.geolocation.getCurrentPosition(() => (window.geo = 'ok'), (e) => (window.geo = 'error ' + e.code)); 1`)
  check('место спрашивают отдельно', await until(async () => (await question()).includes('где вы находитесь')), await question())
  await answer('never')
  check('запрет дошёл до страницы', await until(async () => (await onPage('window.geo')) === 'error 1'), await onPage('window.geo'))
  await settings()
  check('ответы видны в настройках', await until(async () => (await rows()).includes('уведомления: разрешено') && (await rows()).includes('местоположение: запрещено')), await rows())
  await send('panel')
  await quit()
  await start(`--data-dir=${perms}`)
  await open3()
  check('разрешение пережило перезапуск', await until(async () => (await onPage('Notification.permission')) === 'granted'), await onPage('Notification.permission'))
  await notify()
  await sleep(800)
  check('и повторно не спрашивают', !(await question()) && (await onPage('window.answer')) === 'granted', await question())
  await settings()
  await until(async () => (await rows()).includes('уведомления'))
  await inSide(`[...document.querySelectorAll('#permissions li')].find(l => l.textContent.includes('уведомления')).querySelector('button').click()`)
  check('«Забыть» убирает из списка', await until(async () => !(await rows()).includes('уведомления') && (await rows()).includes('местоположение')), await rows())
  check('и со страницы', await until(async () => (await onPage('Notification.permission')) === 'default'), await onPage('Notification.permission'))
  await inSide(`document.querySelector('#permissions li button').click()`)
  await until(async () => !(await rows()))
  await send('panel')
  // Приватная спрашивает сама и в обычные настройки ничего не пишет.
  // Обычную уводим с этой страницы, чтобы дальше говорить только с приватной.
  await send('navigate', { text: `${base}/a` })
  await until(async () => (await activeTitle()) === 'A')
  await send('newPrivate')
  await open3()
  await notify()
  check('приватная тоже спрашивает', await until(async () => (await question()).includes('уведомления')), await question())
  await answer('yes')
  await until(async () => (await onPage('window.answer')) === 'granted')
  await settings()
  await sleep(1000)
  check('ответ из приватной не запоминается', !(await rows()), await rows())
  await send('panel')
  // Ушли со страницы, не ответив: вопрос снимается.
  await onPage(`navigator.geolocation.getCurrentPosition(() => 0, () => 0); 1`)
  await until(async () => !!(await question()))
  await send('navigate', { text: `${base}/a` })
  check('со сменой страницы вопрос снимается', await until(async () => !(await question())), await question())
  await quit()

  // Установка: всё уводим в папку проверки и свой раздел реестра, настоящие не трогаем.
  const installRoot = join(data, 'install')
  const overrides = [`--install-root=${installRoot}`, `--registry-root=${registryRoot}`]
  const installed = join(installRoot, 'Programs', 'miniweb', 'miniweb.exe')
  const shortcut = join(installRoot, 'menu', 'miniweb.lnk')
  const registry = (key) => {
    try {
      return execFileSync('reg', ['query', `HKCU\\${registryRoot}\\${key}`], { stdio: ['ignore', 'pipe', 'ignore'] }).toString()
    } catch {
      return ''
    }
  }
  const page2 = join(data, 'Страница с диска #1.html')
  writeFileSync(page2, '<!doctype html><meta charset=utf-8><title>DiskPage</title>')
  const profile = join(data, 'installing')
  // Путь к файлу, как его передаёт Windows браузеру по умолчанию.
  await start(`--data-dir=${profile}`, ...overrides, page2)
  check('файл с диска открывается по пути', await until(async () => (await titles()) === 'DiskPage'), `${await titles()} ${(await state()).address}`)
  await send('panel', { kind: 'settings' })
  check('установку предлагают кнопкой', await until(() => inSide(`!!document.getElementById('install') && !document.getElementById('default-app')`)))
  check('пока не нажали, ничего не установлено', !existsSync(installed) && !registry('Clients'))
  await clickSide('#install')
  check('установка прошла', await until(async () => (await inSide(`document.getElementById('install-status')?.textContent ?? ''`)).includes('Установлено')), await inSide(`document.getElementById('install-status')?.textContent ?? ''`))
  check('программа и ярлык на месте', existsSync(installed) && existsSync(shortcut))
  check('в реестре браузер и запись для удаления', registry('Clients\\StartMenuInternet\\miniweb\\Capabilities\\URLAssociations').includes('miniwebURL') && registry('Microsoft\\Windows\\CurrentVersion\\Uninstall\\miniweb').includes('--uninstall') && registry('Classes\\miniwebURL\\shell\\open\\command').includes('--link "%1"'))
  check('после установки можно выбрать по умолчанию', await until(() => inSide(`!!document.getElementById('default-app')`)))
  await quit()
  // После обновления с прежней версии команда в реестре сама становится нынешней.
  const command = `HKCU\\${registryRoot}\\Classes\\miniwebURL\\shell\\open\\command`
  execFileSync('reg', ['add', command, '/ve', '/d', `"${installed}" "%1"`, '/f'], { stdio: 'ignore' })
  program = installed
  await start(`--data-dir=${profile}`, ...overrides)
  check('команда прежней версии в реестре обновляется', await until(async () => registry('Classes\\miniwebURL\\shell\\open\\command').includes('--link')))
  await quit()
  program = exe
  execFileSync(installed, ['--uninstall', '--hidden', `--data-dir=${profile}`, ...overrides])
  check('удаление убирает программу', await until(async () => !existsSync(installed) && !existsSync(shortcut), 20000))
  check('и записи в реестре', !registry('Clients\\StartMenuInternet\\miniweb') && !registry('Microsoft\\Windows\\CurrentVersion\\Uninstall\\miniweb') && !registry('Classes\\miniwebURL') && !registry('RegisteredApplications').includes('miniweb  '))
  check('а данные пользователя остаются', existsSync(join(profile, 'webview')))

  // Ссылка с кавычкой внутри, как её разобрала бы Windows из `--link "%1"`: своих ключей она не приносит.
  // Папка данных у `--link` всегда обычная, поэтому подменяем саму LOCALAPPDATA, а браузер с ней уже открыт.
  const local = join(data, 'local')
  const evil = join(data, 'evil')
  await start(`--data-dir=${join(local, 'miniweb')}`)
  const linked = (path) => spawn(exe, [`--link "${base}${path}" --hidden "--data-dir=${evil}"`], { env: { ...process.env, LOCALAPPDATA: local }, windowsVerbatimArguments: true, stdio: 'ignore' })
  linked('/b')
  check('ссылка от Windows открывается', await until(async () => (await activeTitle()) === 'B'), await titles())
  check('ключи из неё не действуют', !existsSync(evil))
  // Вкладка, где ссылка оказалась файлом, пуста, но её страница жива: следующая ссылка открывается и в ней.
  const linkedDir = join(data, 'linked-loads')
  mkdirSync(linkedDir)
  await send('panel', { kind: 'settings' })
  await until(() => inSide(`!!document.getElementById('download-dir')`))
  await inSide(`chrome.webview.postMessage(${JSON.stringify({ cmd: 'downloadDir', path: linkedDir })})`)
  await until(async () => (await inSide(`document.getElementById('download-dir').textContent`)).toLowerCase() === linkedDir.toLowerCase())
  await send('panel')
  await send('new')
  await until(async () => (await state()).tabs.length === 2)
  linked('/file.bin')
  await until(async () => existsSync(join(linkedDir, 'miniweb-e2e-file.bin')) && (await state()).address === '')
  linked('/a')
  check('ссылка после ссылки на файл открывается', await until(async () => (await activeTitle()) === 'A' && (await state()).tabs.length === 2 && !!(await site('/a'))), JSON.stringify(await state()))
  await quit()

  // Обновление: копия программы, свой сервер вместо GitHub.
  const portable = join(data, 'portable', 'miniweb.exe')
  mkdirSync(join(data, 'portable'), { recursive: true })
  copyFileSync(exe, portable)
  program = portable
  const updating = [`--data-dir=${join(data, 'updating')}`, `--update-url=${base}/release/latest`]
  await start(...updating)
  const updateStatus = () => inSide(`document.getElementById('update-status')?.textContent ?? ''`)
  await send('panel', { kind: 'settings' })
  await clickSide('#app-check')
  check('выпусков нет (404) — без ошибок', await until(async () => (await updateStatus()) === 'Новых версий нет'), await updateStatus())
  const offered = (digest) => ({ tag_name: 'v99.0.0', body: '- что-то новое', assets: [{ name: 'miniweb.exe', size: fresh.length, digest, browser_download_url: `${base}/release/miniweb.exe` }] })
  release = offered(`sha256:${'0'.repeat(64)}`)
  await clickSide('#app-check')
  check('новая версия предлагается', await until(() => inSide(`!!document.getElementById('app-apply')`)), await updateStatus())
  check('но сама не скачивается', !hits['/release/miniweb.exe'])
  await clickSide('#app-apply')
  check('чужой отпечаток не ставится', await until(async () => (await updateStatus()).includes('не совпадает'), 20000), await updateStatus())
  check('и программа не тронута', readFileSync(portable).equals(readFileSync(exe)))
  release = offered(`sha256:${createHash('sha256').update(fresh).digest('hex')}`)
  // Новый отпечаток берётся новой проверкой: прежняя находка сбрасывается перезапуском.
  await quit()
  await start(...updating)
  await send('panel', { kind: 'settings' })
  await clickSide('#app-check')
  await clickSide('#app-apply')
  check('новый файл на месте', await until(async () => (await updateStatus()).includes('на месте'), 20000) && readFileSync(portable).equals(fresh), await updateStatus())
  check('прежний отодвинут', existsSync(join(data, 'portable', 'miniweb.old.exe')))
  await send('panel')
  check('в панели есть кнопка «Обновление»', await until(() => inUi(`!!document.querySelector('.fresh')`)))
  await send('panel', { kind: 'settings' })
  copyFileSync(exe, portable)
  await clickSide('#app-restart')
  check('перезапуск закрывает старую', await gone())
  check('и открывает новую', await until(async () => (await state()).tabs.length, 20000))
  check('новая убирает прежний файл', await until(async () => !existsSync(join(data, 'portable', 'miniweb.old.exe')), 20000))
  // Новую запустили не мы: находим по пути и закрываем.
  execFileSync('pwsh', ['-NoProfile', '-Command', `Get-Process miniweb | Where-Object Path -eq '${portable}' | ForEach-Object { taskkill /PID $_.Id | Out-Null }`])
  await until(async () => !(await targets().then(() => true).catch(() => false)))
  program = exe

  // Копия всех данных: сохранить в одном профиле, восстановить в другом.
  const copyFrom = join(data, 'copy-a')
  const copyTo = join(data, 'copy-b')
  const post = (message) => inSide(`chrome.webview.postMessage(${JSON.stringify(message)})`)
  const settingsPanel = async () => {
    await send('panel', { kind: 'settings' })
    await until(() => inSide(`!!document.getElementById('backup')`))
  }
  const passwordsPanel = async () => {
    await send('panel', { kind: 'passwords' })
    await until(() => inSide(`!!document.querySelector('form')`))
  }
  const unlockMaster = async () => {
    if (!(await until(() => inSide(`!!document.getElementById('pw-master')`), 2500))) return false
    await inSide(`(() => { for (const id of ['pw-master', 'pw-repeat']) { const e = document.getElementById(id); if (e) { e.value = 'master-1'; e.dispatchEvent(new Event('input', { bubbles: true })) } } })()`)
    await clickSide('#pw-unlock')
    return true
  }
  const backupStatus = () => inSide(`document.getElementById('bk-status')?.textContent ?? ''`)
  const logins = () => inSide(`document.body.innerText`)
  await start(`--data-dir=${copyFrom}`)
  await ready(copyFrom)
  await send('navigate', { text: `${base}/a` })
  await until(async () => (await activeTitle()) === 'A')
  await send('bookmark')
  await send('pin')
  await send('set', { key: 'theme', value: 'dark' })
  await passwordsPanel()
  await post({ cmd: 'libImport', text: '<DL><p><DT><A HREF="https://tagged.test/" TAGS="особая">Помеченная</A></DL>' })
  await post({ cmd: 'pwAdd', url: 'https://copy.test', username: 'me', password: 'copy-secret-pw' })
  await post({ cmd: 'pwAdd', url: base, username: 'guarded-user', password: 'guarded-secret-pw' })
  await sleep(500)
  await post({ cmd: 'pwProtect', on: true })
  await unlockMaster()
  // Мастер-пароль проверяется в стороне: ждём итог, иначе закрытие панели отменит защиту.
  await until(async () => (await inSide(`document.getElementById('pw-status')?.textContent ?? ''`)).includes('под мастер-паролем'))
  await send('panel')
  await settingsPanel()
  await post({ cmd: 'bkSave', password: 'short' })
  check('короткий пароль копии не принимается', await until(async () => (await backupStatus()).includes('не меньше')), await backupStatus())
  await post({ cmd: 'bkSave', password: 'copy-pass-1' })
  await unlockMaster()
  check('копия сохранена', await until(async () => (await backupStatus()).includes('паролей: 2')), await backupStatus())
  const copyFile = join(copyFrom, 'miniweb-copy.mwb')
  const copied = readFileSync(copyFile, 'utf8')
  check('в копии нет открытых данных', copied.startsWith('MWB1') && !['copy-secret-pw', 'guarded-secret-pw', 'copy.test', base].some((m) => copied.includes(m) || Buffer.from(copied.split('\n')[2], 'base64').includes(m)))
  await send('panel')
  await quit()

  await start(`--data-dir=${copyTo}`)
  await ready(copyTo)
  // Свой другой пароль той же записи: восстановление не должно его затереть.
  await passwordsPanel()
  await post({ cmd: 'pwAdd', url: 'https://copy.test', username: 'me', password: 'other-own-pw' })
  await post({ cmd: 'libImport', text: '<DL><p><DT><A HREF="https://tagged.test/">Моё название</A></DL>' })
  await sleep(500)
  await send('panel')
  await settingsPanel()
  await post({ cmd: 'bkLoad', password: 'wrong-pass-1', text: copied })
  check('с чужим паролем копия не открывается', await until(async () => (await backupStatus()).includes('не подходит')), await backupStatus())
  // Выбор файла в панели: так же, как это сделал бы человек.
  await inSide(`(() => { const p = document.getElementById('bk-pass'); p.value = 'copy-pass-1'; p.dispatchEvent(new Event('input', { bubbles: true }))
    const f = document.getElementById('bk-file'); const t = new DataTransfer(); t.items.add(new File([${JSON.stringify(copied)}], 'miniweb-copy.mwb')); f.files = t.files; f.dispatchEvent(new Event('change', { bubbles: true })) })()`)
  check('перед защищёнными паролями спрашивают мастер-пароль', await unlockMaster())
  check('восстановление прошло', await until(async () => (await backupStatus()).includes('Восстановлено')), await backupStatus())
  check('плитка из копии вернулась', await until(() => inUi(`!!document.querySelector('.dial [data-dial$="/a"]')`)))
  check('тема из копии вернулась', await until(async () => (await inSide(`document.querySelector('input[name=theme]:checked')?.parentElement.textContent`))?.includes('Тёмная')))
  await send('panel')
  await send('panel', { kind: 'bookmarks' })
  check('избранное из копии на месте', await until(() => inSide(`[...document.querySelectorAll('.mark')].some(m => m.textContent.includes('A'))`)), await logins())
  check('своё название копия не заменила', await until(() => inSide(`[...document.querySelectorAll('.mark')].some(m => m.textContent.includes('Моё название'))`)), await logins())
  await send('panel')
  await passwordsPanel()
  const all = async () => {
    const text = await logins()
    return ['copy.test', '(второй пароль)', 'guarded-user'].every((m) => text.includes(m))
  }
  check('пароли из копии на месте, свой не затёрт', await until(all), await logins())
  check('защищённый остался под мастер-паролем', await until(() => inSide(`[...document.querySelectorAll('.login')].some(l => l.textContent.includes('guarded-user') && l.querySelector('.ic-lock'))`)), await inSide(`[...document.querySelectorAll('.login')].map(l => l.textContent).join('|')`))
  await send('panel')
  await quit()

  // Технический журнал: сбой вкладки записывается, адресов в нём нет.
  const logged = join(data, 'journal')
  await start(`--data-dir=${logged}`)
  await ready(logged)
  await send('navigate', { text: `${base}/a` })
  await until(async () => (await activeTitle()) === 'A')
  const journal = () => (existsSync(join(logged, 'miniweb.log')) ? readFileSync(join(logged, 'miniweb.log'), 'utf8') : '')
  check('без сбоев журнала нет', journal() === '', journal())
  const crash = await site('/a')
  const socket = new WebSocket(crash.webSocketDebuggerUrl)
  await new Promise((ok, no) => ((socket.onopen = ok), (socket.onerror = no)))
  socket.send(JSON.stringify({ id: 1, method: 'Page.crash' }))
  check('упавшая вкладка записана в журнал', await until(async () => journal().includes('Страница упала')), journal())
  socket.close()
  check('в журнале нет адресов', !journal().includes('127.0.0.1') && !journal().includes('http'), journal())
  await send('panel', { kind: 'settings' })
  check('журнал можно открыть из настроек', await until(() => inSide(`!!document.getElementById('journal')`)))
  await send('panel')
  await quit()

  // Приватная вкладка: отдельный профиль, чтобы в нём искать следы на диске.
  const incognito = join(data, 'incognito')
  await start(`--data-dir=${incognito}`)
  const count2 = (css) => inUi(`document.querySelectorAll('${css}').length`)
  await send('navigate', { text: `${base}/normal-mark` })
  await until(async () => (await activeTitle()) === 'NormalTitleMark')
  const privateDir = join(data, 'private-loads')
  mkdirSync(privateDir, { recursive: true })
  await send('panel', { kind: 'settings' })
  await until(() => inSide(`!!document.getElementById('download-dir')`))
  await inSide(`chrome.webview.postMessage(${JSON.stringify({ cmd: 'downloadDir', path: privateDir })})`)
  await until(async () => (await inSide(`document.getElementById('download-dir').textContent`)).toLowerCase() === privateDir.toLowerCase())
  await send('panel')
  await send('newPrivate')
  check('приватная вкладка открывается и видна', await until(async () => (await count2('.tab.private.active')) === 1 && (await inUi(`!!document.querySelector('.incognito')`))))
  await send('navigate', { text: `${base}/private-mark` })
  check('в приватной открываются сайты', await until(async () => (await activeTitle()) === 'PrivateTitleMark'), await titles())
  await evaluate(await site('/private-mark'), `document.cookie = 'seen=PRIVATECOOKIE; max-age=3600'; localStorage.setItem('mark', 'PRIVATESTORE')`)
  await send('new')
  await send('navigate', { text: `${base}/b` })
  await until(async () => (await activeTitle()) === 'B')
  const traces = await evaluate(await site('/b'), `document.cookie + '|' + localStorage.getItem('mark')`)
  check('обычная вкладка не видит cookies и память приватной', traces === '|null', traces)
  check('обычная вкладка не помечена приватной', (await count2('.tab.private.active')) === 0 && !(await inUi(`!!document.querySelector('.incognito')`)))
  const privateId = () => inUi(`+document.querySelector('.tab.private').dataset.tab`)
  await send('activate', { id: await privateId() })
  await evaluate(await site('/private-mark'), `u.value = 'ghost'; p.value = 'ghost-pw'; document.querySelector('form').requestSubmit()`)
  await evaluate(await site('/private-mark'), `chrome.webview.postMessage({ miniweb: 'login', u: 'ghost', p: 'ghost-pw' })`)
  await sleep(800)
  check('в приватной пароль сохранить не предлагают', !(await inUi(`!!document.querySelector('.offer')`)))
  // Заблокированное в приватной в журнал не пишется: он остаётся на виду и после её закрытия.
  await send('navigate', { text: `${base.replace('127.0.0.1', 'localhost')}/ads` })
  check('в приватной реклама тоже блокируется', await until(async () => /[1-9]/.test((await state()).shield)), (await state()).shield)
  await send('panel', { kind: 'blocker' })
  await until(() => inSide(`!!document.getElementById('filter')`))
  await sleep(500)
  check('но в журнал не попадает', (await inSide(`[...document.querySelectorAll('li')].filter(l => l.title.includes('localhost')).length`)) === 0, await inSide(`document.body.innerText`))
  await send('panel')
  await send('navigate', { text: `${base}/private-mark` })
  await until(async () => (await activeTitle()) === 'PrivateTitleMark')
  await send('panel', { kind: 'blocker' })
  check('настройки сайта из приватной не меняются', await until(async () => (await inSide(`document.body.innerText`)).includes('не меняются') && !(await inSide(`!!document.getElementById('site-level') || !!document.getElementById('awake')`))))
  await send('siteLevel', { level: 'off' })
  await send('awake', { on: true })
  await send('panel')
  await evaluate(await site('/private-mark'), `open('${base}/popup'); 1`)
  check('окно из приватной тоже приватное', await until(async () => (await count2('.tab.private')) === 2 && (await count2('.tab')) === 4), await titles())
  await evaluate(await site('/popup'), 'window.close()')
  await until(async () => (await count2('.tab')) === 3)
  await send('activate', { id: await privateId() })
  await send('tabAction', { id: await privateId(), action: 'duplicate' })
  check('копия приватной тоже приватная', await until(async () => (await count2('.tab.private')) === 2), await titles())
  await inUi(`document.querySelector('.tab.private.active .x').click()`)
  await until(async () => (await count2('.tab')) === 3)
  await send('activate', { id: await privateId() })
  await send('navigate', { text: `${base}/file.bin` })
  check('загрузка из приватной идёт в ту же папку', await until(async () => existsSync(join(privateDir, 'miniweb-e2e-file.bin')), 15000))
  await send('panel', { kind: 'downloads' })
  await until(() => inSide(`!!document.querySelector('h2')`))
  await sleep(800)
  check('но в список загрузок не попадает', (await inSide(`document.querySelectorAll('.load').length`)) === 0)
  await send('panel', { kind: 'history' })
  await until(() => inSide(`!!document.querySelector('.visit')`))
  const visited = await inSide(`[...document.querySelectorAll('.visit .row span')].map(e => e.textContent).join('|')`)
  check('приватной нет в истории', visited.includes('NormalTitleMark') && !visited.includes('PrivateTitleMark'), visited)
  await send('panel')
  // Закрытую приватную не вернуть.
  await send('navigate', { text: `${base}/private-mark?again` })
  await sleep(800)
  await inUi(`document.querySelector('.tab.private.active .x').click()`)
  await until(async () => (await count2('.tab.private')) === 0)
  await send('tabAction', { id: await inUi(`+document.querySelector('.tab').dataset.tab`), action: 'reopen' })
  await sleep(800)
  check('закрытая приватная не возвращается', (await count2('.tab')) === 2 && !(await titles()).includes('Private'), await titles())
  // Выходим с открытой и активной приватной.
  await send('newPrivate')
  await send('navigate', { text: `${base}/private-mark` })
  await until(async () => (await activeTitle()) === 'PrivateTitleMark')
  await sleep(2500)
  await quit()
  await start(`--data-dir=${incognito}`)
  check('после перезапуска приватных вкладок нет', (await count2('.tab')) === 2 && (await count2('.tab.private')) === 0 && !(await titles()).includes('Private'), await titles())
  await quit()
  // Ищем метки во всех файлах профиля, в том числе у самого WebView2.
  const found2 = (mark) => readdirSync(incognito, { recursive: true, withFileTypes: true }).filter((f) => f.isFile()).map((f) => join(f.parentPath, f.name)).filter((path) => {
    try {
      const bytes = readFileSync(path)
      return bytes.includes(mark) || bytes.includes(Buffer.from(mark, 'utf16le'))
    } catch {
      return false
    }
  })
  check('поиск по диску вообще что-то находит', found2('normal-mark').length > 0)
  const left = ['private-mark', 'PrivateTitleMark', 'PRIVATECOOKIE', 'PRIVATESTORE', 'ghost-pw'].flatMap((m) => found2(m).map((f) => `${m}: ${f}`))
  check('приватная не оставила на диске ничего', left.length === 0, left.join('; '))

  // Быстрый доступ: плитки на пустой вкладке.
  const dialDir = `--data-dir=${join(data, 'dial')}`
  await start(dialDir)
  await ready(join(data, 'dial'))
  const tiles = () => inUi(`[...document.querySelectorAll('.dial [data-dial] .name')].map(e => e.textContent).join()`)
  const uiClick = (css) => until(() => inUi(`(e => e && (e.click(), true))(document.querySelector(${JSON.stringify(css)}))`))
  const put = (css, value) => inUi(`(() => { const e = document.querySelector('${css}'); e.value = ${JSON.stringify(value)}; e.dispatchEvent(new Event('input', { bubbles: true })) })()`)
  check('пустая вкладка: быстрый доступ без страницы', (await until(() => inUi(`!!document.querySelector('.dial #dial-add')`))) && (await targets()).length === 1, `${(await targets()).length}`)
  await uiClick('#dial-add')
  await until(() => inUi(`!!document.querySelector('#dial-url')`))
  await put('#dial-url', 'просто слова')
  await uiClick('#dial-save')
  check('слова вместо адреса плиткой не становятся', await until(async () => (await state()).notice.includes('не адрес')) && (await tiles()) === '', await tiles())
  await uiClick('#dial-add')
  await until(() => inUi(`!!document.querySelector('#dial-url')`))
  await put('#dial-url', `${base}/a`)
  await put('#dial-name', 'Первый')
  await uiClick('#dial-save')
  check('сайт добавляется с пустой вкладки', await until(async () => (await tiles()) === 'Первый'), await tiles())
  await uiClick('.dial .open')
  check('щелчок по плитке открывает сайт, панель снова полоска', await until(async () => (await activeTitle()) === 'A' && (await inUi('innerHeight')) <= 80), `${await titles()} ${await inUi('innerHeight')}`)
  await send('navigate', { text: `${base}/iconic` })
  await until(() => inUi(`!!document.querySelector('.tab.active img')`))
  await uiClick('.bar .pin')
  check('«В быстрый доступ» одним нажатием со страницы', await until(() => inUi(`document.querySelector('.bar .pin').classList.contains('pressed')`)))
  await send('new')
  check('обе плитки, у сайта свой значок', await until(async () => (await tiles()) === 'Первый,Iconic' && (await inUi(`document.querySelectorAll('.dial [data-dial] img').length`)) === 2), await tiles())
  await uiClick('#dial-add')
  await until(() => inUi(`!!document.querySelector('#dial-url')`))
  await uiClick('#dial-add')
  // Мышью: вторую плитку на место первой; пока несём, копия под мышью.
  const dragTile = (stage) => inUi(`(() => { const t = [...document.querySelectorAll('.dial [data-dial] .open')]; const from = t.at(-1), a = from.getBoundingClientRect(), b = t[0].getBoundingClientRect()
    const fire = (el, type, x, y) => el.dispatchEvent(new PointerEvent(type, { bubbles: true, button: 0, buttons: 1, clientX: x, clientY: y, pointerId: 1 }))
    ${stage === 'take' ? "fire(from, 'pointerdown', a.left + 20, a.top + 20); fire(window, 'pointermove', b.left + 30, b.top + 30)" : "fire(window, 'pointerup', 0, 0)"} })()`)
  await dragTile('take')
  check('несомая плитка едет под мышью', await until(() => inUi(`document.querySelector('.tile-ghost')?.textContent.includes('Iconic') && Math.abs(parseFloat(document.querySelector('.tile-ghost').style.left) - document.querySelector('.dial [data-dial]').getBoundingClientRect().left) < 40`)))
  await dragTile('put')
  check('перетаскивание меняет порядок плиток', await until(async () => (await tiles()) === 'Iconic,Первый' && !(await inUi(`!!document.querySelector('.tile-ghost')`))), await tiles())
  await uiClick('.dial [data-dial] .edit')
  await until(() => inUi(`!!document.querySelector('.rename input')`))
  await put('.rename input', 'Значок')
  await uiClick('.rename button')
  check('плитка переименовывается', await until(async () => (await tiles()) === 'Значок,Первый'), await tiles())
  await quit()
  await start(dialDir)
  // Восстановленная активная вкладка пустая: плитки на месте.
  check('плитки переживают перезапуск в том же порядке', await until(async () => (await tiles()) === 'Значок,Первый'), await tiles())
  const inside = () => inUi(`(() => { const d = document.querySelector('.dial'); if (!d) return false; const r = d.querySelector('[data-dial]').getBoundingClientRect(); return r.width > 0 && r.height > 0 && r.bottom <= innerHeight && r.right <= innerWidth })()`)
  for (const [tabsAt, bar] of [['left', 'top'], ['right', 'bottom'], ['hidden', 'bottom'], ['top', 'bottom'], ['top', 'top']]) {
    await send('set', { key: 'tabs', value: tabsAt })
    await send('set', { key: 'bar', value: bar })
    await sleep(400)
    check(`быстрый доступ виден: вкладки ${tabsAt}, панель ${bar}`, await until(inside))
  }
  await uiClick('.dial [data-dial] .del')
  await sleep(300)
  check('одно нажатие на крестик не убирает', (await tiles()) === 'Значок,Первый', await tiles())
  await uiClick('.dial [data-dial] .del')
  check('второе убирает', await until(async () => (await tiles()) === 'Первый'), await tiles())
  await uiClick('#dial-add')
  await send('navigate', { text: `${base}/b` })
  await until(async () => (await activeTitle()) === 'B')
  await send('new')
  await uiClick('#dial-add')
  check('открытую вкладку можно выбрать вместо набора', await until(() => inUi(`[...document.querySelectorAll('.offer-site')].some(b => b.textContent.includes('B'))`)))
  await inUi(`[...document.querySelectorAll('.offer-site')].find(b => b.textContent.includes('B')).click()`)
  check('и она становится плиткой', await until(async () => (await tiles()) === 'Первый,B'), await tiles())
  // Виды плиток: по кругу и листами.
  const layout = () => inUi(`document.querySelector('.dial')?.dataset.layout`)
  await uiClick('#dial-layout [data-choice="circle"]')
  const hub = () => inUi(`document.querySelector('.hub b')?.textContent`)
  check('плитки по кругу, в середине — верхняя', await until(async () => (await layout()) === 'circle' && (await hub()) === 'Первый'), `${await layout()} ${await hub()}`)
  await uiClick('#dial-forward')
  check('кольцо поворачивается', await until(async () => (await hub()) === 'B' && (await inUi(`document.querySelector('.tile.top .name').textContent`)) === 'B'), await hub())
  for (let i = 0; i < 10; i++) await send('dialAdd', { url: `${base}/more${i}`, title: `Ещё ${i}` })
  check('на кольце не больше десяти, счёт идёт по всем', await until(async () => (await inUi(`document.querySelectorAll('.dial [data-dial]').length`)) === 10 && (await inUi(`document.querySelector('.hub small').textContent`)).endsWith('из 12')))
  await uiClick('#dial-layout [data-choice="pages"]')
  const onSheet = () => inUi(`document.querySelectorAll('.dial [data-dial]').length + ' ' + document.querySelectorAll('.pager [data-page]').length + ' ' + !!document.querySelector('#dial-add')`)
  check('листами: шесть на листе, три листа', await until(async () => (await onSheet()) === '6 3 false'), await onSheet())
  const stage = () => inUi(`JSON.stringify(document.getElementById('dial-next').getBoundingClientRect())`)
  const pagerAt = await stage()
  await uiClick('.pager [data-page="2"]')
  check('на последнем листе «Добавить сайт», стрелки не прыгают', await until(async () => (await onSheet()) === '0 3 true') && (await stage()) === pagerAt, `${await onSheet()} ${pagerAt} ${await stage()}`)
  await uiClick('#dial-next')
  check('стрелка листает по кругу', await until(async () => (await tiles()).startsWith('Первый,B')), await tiles())
  await inUi(finger('.dial', 120))
  check('палец вправо: лист назад', await until(async () => (await onSheet()) === '0 3 true'), await onSheet())
  await inUi(finger('.dial', -120))
  check('палец влево: лист вперёд', await until(async () => (await tiles()).startsWith('Первый,B')), await tiles())
  for (let i = 0; i < 10; i++) await send('dialRemove', { url: `${base}/more${i}` })
  await uiClick('#dial-layout [data-choice="grid"]')
  await until(async () => (await layout()) === 'grid' && (await tiles()) === 'Первый,B')
  await quit()

  // Группы вкладок: видна только своя, чужая выгружается и молчит.
  const groupDir = `--data-dir=${join(data, 'groups')}`
  await start(groupDir)
  await ready(join(data, 'groups'))
  // На кнопках только номера; имя — в подсказке перед скобкой.
  const nameOf = "b.title.split(' (Ctrl')[0]"
  const chips = () => inUi(`[...document.querySelectorAll('.groups .pick')].map(b => ${nameOf}).join()`)
  const current = () => inUi(`[...document.querySelectorAll('.groups .pick.current')].map(b => ${nameOf})[0]`)
  const chip = (name) => inUi(`[...document.querySelectorAll('.groups .pick')].find(b => ${nameOf} === ${JSON.stringify(name)}).click()`)
  const places = () => inUi(`JSON.stringify([...document.querySelectorAll('.groups .chip')].map(e => { const r = e.getBoundingClientRect(); return [r.x, r.y, r.width, r.height] }))`)
  const widths = () => inUi(`[...new Set([...document.querySelectorAll('.tabs .tab')].map(e => e.getBoundingClientRect().width))].join()`)
  const group = (action, id, more = {}) => send('group', { action, id, ...more })
  const fillIn = (path, id, property, text) =>
    until(async () => (await evaluate(await site(path), `(() => { const e = document.getElementById('${id}'); if (document.readyState !== 'complete' || !e) return ''; return e.${property} = '${text}' })()`)) === text)
  check('сначала одна группа', (await chips()) === 'Группа 1', await chips())
  await send('navigate', { text: `${base}/a` })
  await until(async () => (await activeTitle()) === 'A')
  await send('new')
  await send('navigate', { text: `${base}/form` })
  check('в форму набрано перед уходом', await fillIn('/form', 'f', 'value', 'набрано'))
  await send('new')
  await send('navigate', { text: `${base}/b` })
  await until(async () => (await titles()) === 'A,Form,B')
  await inUi(`document.querySelector('.tabs .groups .add').click()`)
  check('новая группа открывается пустой', await until(async () => (await current()) === 'Группа 2' && (await titles()) === 'Новая вкладка'), `${await chips()} ${await titles()}`)
  check('на кнопках групп только номера', (await inUi(`[...document.querySelectorAll('.groups .pick')].map(b => b.textContent).join()`)) === '1,2')
  const [placed, broad] = [await places(), await widths()]
  await chip('Группа 1')
  await until(async () => (await current()) === 'Группа 1')
  check('переключение групп не двигает их кнопки', (await places()) === placed, `${placed} / ${await places()}`)
  check('и не меняет ширину вкладок', (await widths()) === broad && !broad.includes(','), `${broad} / ${await widths()}`)
  await chip('Группа 2')
  await until(async () => (await current()) === 'Группа 2')
  check('чужие страницы выгружены, с набранным — осталась', await until(async () => !(await site('/a')) && !(await site('/b')) && !!(await site('/form'))), (await targets()).map((t) => t.url.slice(0, 60)).join(' '))
  check('оставшаяся без звука', await until(async () => (await evaluate(await site('/form'), 'window.__muted')) === true))
  check('чужих названий и адресов на панели нет', await inUi(`![document.body.innerText, document.querySelector('form input').value, ...[...document.querySelectorAll('[title]')].map(e => e.title)].some(t => /Form|[0-9][/](a|b)$|^(A|B)$/.test(t.trim()))`))
  await send('navigate', { text: `${base}/iconic` })
  await until(async () => (await activeTitle()) === 'Iconic')
  await send('panel', { kind: 'search' })
  await until(() => inSide(`!!document.querySelector('input')`))
  check('в поиске по вкладкам только своя группа', !(await inSide(`[...document.querySelectorAll('li')].some(li => li.textContent.includes('Вкладка') && li.textContent.includes('/b'))`)))
  await send('panel')
  await send('panel', { kind: 'tabs' })
  check('по вкладке в списке правая кнопка открывает своё меню, а не меню страницы', await until(() => inSide(`document.querySelector('li.tab') && !document.querySelector('li.tab .name').dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true }))`)))
  check('в списке вкладок только своя группа и метки групп', await until(() => inSide(`[...document.querySelectorAll('li.tab')].map(li => li.textContent.replace('×', '').trim()).join() === 'Iconic' && [...document.querySelectorAll('.groups .pick')].map(b => b.textContent).join() === '1,2'`)))
  await send('panel')
  await group('rename', 2, { name: '  Кино  ' })
  check('группа переименовывается', await until(async () => (await chips()) === 'Группа 1,Кино'), await chips())
  await inUi(`document.querySelectorAll('.groups .pick')[1].dispatchEvent(new MouseEvent('dblclick', { bubbles: true }))`)
  check('двойной щелчок по кнопке открывает поле имени', await until(() => inUi(`document.querySelector('.group-name input')?.value === 'Кино'`)))
  await inUi(`(() => { const e = document.querySelector('.group-name input'); e.value = 'Отдых'; e.dispatchEvent(new Event('input', { bubbles: true })); e.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true })) })()`)
  check('и имя с клавиатуры принимается', await until(async () => (await chips()) === 'Группа 1,Отдых'), await chips())
  await chip('Группа 1')
  check('щелчок по метке возвращает вкладки и активную', await until(async () => (await titles()) === 'A,Form,B' && (await activeTitle()) === 'B'), `${await titles()} ${await activeTitle()}`)
  check('набранное цело, звук вернулся', await until(async () => (await evaluate(await site('/form'), `document.getElementById('f').value + window.__muted`)) === 'набраноfalse'))
  check('а чужая теперь выгружена', await until(async () => !(await site('/iconic'))))

  // «Остальные», соседи и закрытые — в пределах группы.
  const idOf = (title) => inUi(`+[...document.querySelectorAll('.tab')].find(t => t.querySelector('.name span:last-child').textContent === ${JSON.stringify(title)}).dataset.tab`)
  await send('tabAction', { id: await idOf('A'), action: 'others' })
  check('«закрыть остальные» — только в своей группе', await until(async () => (await titles()) === 'A'), await titles())
  await chip('Отдых')
  check('в другой всё на месте', await until(async () => (await titles()) === 'Iconic'), await titles())
  await send('tabAction', { id: await idOf((await activeTitle())), action: 'reopen' })
  await sleep(500)
  check('закрытое в первой группе здесь не возвращается', (await titles()) === 'Iconic', await titles())
  await chip('Группа 1')
  await until(async () => (await titles()) === 'A')
  await send('tabAction', { id: await idOf((await activeTitle())), action: 'reopen' })
  check('а там возвращается', await until(async () => (await titles()).split(',').length === 2), await titles())

  // Перенос вкладки: мышью на метку группы.
  await until(async () => (await activeTitle()) !== 'Новая вкладка')
  const moved = await activeTitle()
  const dragToChip = (stage) => inUi(`(() => { const from = document.querySelector('.tab.active .name'), a = from.getBoundingClientRect()
    const b = [...document.querySelectorAll('.groups .chip')][1].getBoundingClientRect()
    const fire = (el, type, x, y) => el.dispatchEvent(new PointerEvent(type, { bubbles: true, button: 0, buttons: 1, clientX: x, clientY: y, pointerId: 1 }))
    ${stage === 'take' ? "fire(from, 'pointerdown', a.left + 10, a.top + 10); fire(window, 'pointermove', b.left + b.width / 2, b.top + b.height / 2)" : "fire(window, 'pointerup', 0, 0)"} })()`)
  await dragToChip('take')
  check('несомая над меткой: метка подсвечена, копия под мышью', await until(() => inUi(`!!document.querySelector('.ghost') && document.querySelectorAll('.groups .chip')[1].classList.contains('drop')`)))
  await dragToChip('put')
  check('отпущенная на метке вкладка переезжает', await until(async () => (await titles()).split(',').length === 1 && !(await titles()).includes(moved)), `${moved}: ${await titles()}`)
  await chip('Отдых')
  check('и лежит в той группе', await until(async () => (await titles()).includes(moved)), await titles())

  for (const [tabsAt, mark] of [['left', '.tabs.column .groups'], ['right', '.tabs.column .groups'], ['hidden', '.bar .groups'], ['top', '.tabs .groups']]) {
    await send('set', { key: 'tabs', value: tabsAt })
    check(`метки групп видны: вкладки ${tabsAt}`, await until(() => inUi(`(() => { const e = document.querySelector('${mark}'); if (!e) return false; const r = e.getBoundingClientRect(); return r.width > 0 && r.height > 0 })()`)))
  }
  await send('set', { key: 'tabs', value: 'left' })
  await send('set', { key: 'tabs_width', value: '44' })
  check('в колонке значков кнопки групп столбиком', await until(() => inUi(`(() => { const [a, b] = [...document.querySelectorAll('.groups .pick')].map(e => e.getBoundingClientRect()); return a.x === b.x && b.y > a.y && a.width === 24 })()`)))
  await send('set', { key: 'tabs', value: 'top' })

  await quit()
  await start(groupDir)
  check('группы переживают перезапуск', await until(async () => (await chips()) === 'Группа 1,Отдых' && (await current()) === 'Отдых'), `${await chips()} ${await current()}`)
  const kept = await titles()
  await chip('Группа 1')
  await until(async () => (await current()) === 'Группа 1')
  await chip('Отдых')
  check('и вкладки каждой на месте', await until(async () => (await titles()) === kept), `${kept} / ${await titles()}`)
  await group('remove', 2, { into: 1 })
  check('удаление с переносом: вкладки целы', await until(async () => (await chips()) === 'Группа 1' && (await titles()).split(',').length >= 3), `${await chips()} ${await titles()}`)
  await group('add', 0)
  await until(async () => (await current()) === 'Группа 2')
  await send('navigate', { text: `${base}/normal-mark` })
  await until(async () => !!(await site('/normal-mark')))
  await group('remove', 2)
  check('удаление с закрытием: страницы и вкладки пропали', await until(async () => (await chips()) === 'Группа 1' && !(await site('/normal-mark'))), await chips())
  for (let i = 0; i < 9; i++) await group('add', 0)
  check('групп не больше девяти', await until(async () => (await chips()).split(',').length === 9 && !(await inUi(`!!document.querySelector('.groups .add')`))), await chips())
  await group('remove', 1, { into: 2 })
  check('после удаления обычные имена идут по номерам кнопок', await until(async () => (await chips()) === Array.from({ length: 8 }, (_, i) => `Группа ${i + 1}`).join()), await chips())
  for (let i = 0; i < 7; i++) await group('remove', await inUi(`+document.querySelectorAll('.groups .pick')[1].dataset.group`), { into: await inUi(`+document.querySelector('.groups .pick').dataset.group`) })
  await until(async () => (await chips()).split(',').length === 1)
  await group('remove', await inUi(`+document.querySelector('.groups .pick').dataset.group`))
  await sleep(300)
  check('последнюю группу удалить нельзя', (await chips()) === 'Группа 1')
  await quit()

  // Обзор вкладок плитками.
  const viewDir = `--data-dir=${join(data, 'overview')}`
  await start(viewDir)
  await ready(join(data, 'overview'))
  for (const [i, path] of ['/a', '/iconic', '/b'].entries()) {
    if (i) await send('new')
    await send('navigate', { text: `${base}${path}` })
    await until(async () => (await titles()).split(',').length === i + 1 && (await activeTitle()) !== 'Новая вкладка')
  }
  await until(async () => (await titles()) === 'A,Iconic,B')
  const cards = () => inSide(`[...document.querySelectorAll('li .card b')].map(e => e.textContent).join()`)
  const chosen = () => inSide(`document.querySelector('li.picked b')?.textContent`)
  const seek = (value) => inSide(`(() => { const e = document.getElementById('overview-search'); e.value = ${JSON.stringify(value)}; e.dispatchEvent(new Event('input', { bubbles: true })) })()`)
  const keyIn = (key) => inSide(`document.getElementById('overview-search').dispatchEvent(new KeyboardEvent('keydown', { key: '${key}', bubbles: true }))`)
  const openOverview = async () => {
    await inUi(`document.querySelector('.bar .overview').click()`)
    return until(() => inSide(`!!document.getElementById('overview-search')`))
  }
  check('кнопка на панели открывает обзор', await openOverview())
  check('плитки всех вкладок с адресами', await until(async () => (await cards()) === 'A,Iconic,B' && (await inSide(`document.querySelector('li small').textContent`)) === `${base}/a`), await cards())
  check('обзор во всю ширину окна', await until(async () => (await inSide('innerWidth')) === (await inUi('innerWidth'))), `${await inSide('innerWidth')} ${await inUi('innerWidth')}`)
  check('отмечена открытая вкладка, курсор в поиске', (await chosen()) === 'B' && (await inSide(`document.activeElement.id`)) === 'overview-search', await chosen())
  await keyIn('ArrowLeft')
  check('стрелка ведёт по плиткам', await until(async () => (await chosen()) === 'Iconic'), await chosen())
  await seek('/b')
  check('поиск по адресу', await until(async () => (await cards()) === 'B'), await cards())
  await seek('icon')
  check('и по названию', await until(async () => (await cards()) === 'Iconic'), await cards())
  await keyIn('Enter')
  check('Enter открывает и закрывает обзор', await until(async () => (await activeTitle()) === 'Iconic' && !(await side())), await activeTitle())
  await openOverview()
  await inSide(`document.querySelector('li .x').click()`)
  check('крестик на плитке закрывает вкладку, обзор остаётся', await until(async () => (await cards()) === 'Iconic,B' && (await titles()) === 'Iconic,B'), `${await cards()} / ${await titles()}`)
  await inSide(`document.querySelector('li.active .x').click()`)
  check('и открытую тоже', await until(async () => (await cards()) === 'B' && !!(await side())), await cards())
  await inSide(`window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }))`)
  check('Esc закрывает обзор', await until(async () => !(await side())))
  await inUi(`document.querySelector('.tabs .groups .add').click()`)
  await until(async () => (await titles()) === 'Новая вкладка')
  await openOverview()
  check('в обзоре только своя группа', await until(async () => (await cards()) === 'Новая вкладка'), await cards())
  await inSide(`document.querySelector('.groups .pick').click()`)
  check('из обзора можно перейти в другую', await until(async () => (await cards()) === 'B'), await cards())
  await inSide(`document.querySelector('li .card').click()`)
  check('щелчок по плитке открывает вкладку', await until(async () => !(await side()) && (await activeTitle()) === 'B'))
  await send('panel', { kind: 'settings' })
  await send('panel')
  await until(async () => !(await side()))
  // Карусель и листы: выбор на виду и запоминается. Шесть вкладок — это два листа.
  const tabList = () => inUi(`[...document.querySelectorAll('.tab')].map(t => +t.dataset.tab)`)
  const own = await tabList()
  for (let i = 0; i < 5; i++) await send('new')
  await until(async () => (await tabList()).length === own.length + 5)
  await send('activate', { id: own[0] })
  await openOverview()
  await clickSide('#overview-layout [data-choice="carousel"]')
  const carousel = () => inSide(`document.getElementById('carousel-at')?.textContent + ' ' + document.querySelectorAll('.view[data-layout="carousel"] li').length`)
  check('обзор каруселью: средняя и две справа', await until(async () => (await carousel()) === '1 / 6 3'), await carousel())
  await clickSide('#carousel-next')
  check('карусель листается', await until(async () => (await carousel()) === '2 / 6 4'), await carousel())
  await inSide(`window.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight' }))`)
  check('и стрелкой', await until(async () => (await carousel()) === '3 / 6 5'), await carousel())
  await inSide(finger('.view', 120))
  check('и пальцем', await until(async () => (await carousel()) === '2 / 6 4'), await carousel())
  await send('panel')
  await until(async () => !(await side()))
  await openOverview()
  check('вид обзора запоминается', await until(async () => (await inSide(`document.querySelector('.view')?.dataset.layout`)) === 'carousel'))
  await clickSide('#overview-layout [data-choice="sheets"]')
  const sheets = () => inSide(`document.querySelectorAll('.view[data-layout="sheets"] li').length + ' ' + document.querySelectorAll('[data-sheet]').length`)
  check('обзор листами: четыре на листе, два листа', await until(async () => (await sheets()) === '4 2'), await sheets())
  await clickSide('#sheet-next')
  check('второй лист', await until(async () => (await sheets()) === '2 2' && (await inSide(`document.querySelector('[data-sheet="1"]').getAttribute('aria-pressed')`)) === 'true'), await sheets())
  await clickSide('#overview-layout [data-choice="grid"]')
  check('и обратно сеткой все шесть', await until(async () => (await inSide(`document.querySelectorAll('.view[data-layout="grid"] li').length`)) === 6))
  await send('panel')
  await until(async () => !(await side()))
  for (const id of (await tabList()).filter((id) => !own.includes(id))) await send('close', { id })
  await until(async () => (await tabList()).length === own.length)
  await openOverview()
  check('кнопку обзора можно переставить в «Изменить вид»', await until(async () => !!(await side())))
  await send('viewEdit', { on: true })
  check('и спрятать', await until(() => inUi(`!!document.querySelector('[data-badge="overview"]')`)))
  await quit()

  // Обновить начисто: кэш долой, вход на сайт остаётся.
  const cacheDir = `--data-dir=${join(data, 'cache-test')}`
  await start(cacheDir)
  await ready(join(data, 'cache-test'))
  await send('navigate', { text: `${base}/cached` })
  await until(async () => (await activeTitle()) === 'Cached')
  const inPage = async (js) => evaluate(await site('/cached'), js)
  await inPage(`(async () => { document.cookie = 'login=yes; max-age=600'; localStorage.setItem('keep', '1'); await (await caches.open('shell')).put('/x', new Response('x')); await navigator.serviceWorker.register('/sw.js'); await fetch('/cached.txt'); await fetch('/cached-other.txt') })()`)
  const cacheLeft = () => inPage(`(async () => [document.cookie, localStorage.getItem('keep'), (await caches.keys()).length, (await navigator.serviceWorker.getRegistrations()).length].join())()`)
  check('у сайта есть кэш, cookie и service worker', await until(async () => (await cacheLeft()) === 'login=yes,1,1,1'), await cacheLeft())
  await inPage(`window.old = true`)
  await send('reload')
  await until(async () => (await inPage(`!window.old && document.readyState === 'complete'`)) === true)
  await inPage(`fetch('/cached.txt').then((r) => r.text())`)
  const [scripts, texts2] = [hits['/cached.js'], hits['/cached.txt']]
  check('обычное обновление берёт файлы из кэша', scripts === 1 && texts2 === 1, `${scripts} ${texts2}`)
  await inPage(`window.old = true`)
  await inUi(`document.querySelector('.bar .hard').click()`)
  check('кнопка «начисто» берёт файлы заново', await until(async () => hits['/cached.js'] === 2 && (await inPage(`!window.old && document.readyState === 'complete'`)) === true), `${hits['/cached.js']}`)
  await inPage(`fetch('/cached.txt').then((r) => r.text())`)
  check('и то, что страница просит позже, тоже', hits['/cached.txt'] === 2, `${hits['/cached.txt']}`)
  check('кэш сайта и service worker удалены, вход остался', await until(async () => (await cacheLeft()) === 'login=yes,1,0,0'), await cacheLeft())
  await inPage(`window.old = true`)
  await send('reload')
  await until(async () => (await inPage(`!window.old && document.readyState === 'complete'`)) === true)
  await inPage(`Promise.all(['/cached.txt', '/cached-other.txt'].map((f) => fetch(f).then((r) => r.text())))`)
  check('потом кэш снова работает, а чужой для страницы не стёрт', hits['/cached.txt'] === 2 && hits['/cached-other.txt'] === 1, `${hits['/cached.txt']} ${hits['/cached-other.txt']}`)
  await quit()

  // Параллельный просмотр.
  const splitDir = `--data-dir=${join(data, 'split')}`
  await start(splitDir)
  await ready(join(data, 'split'))
  for (const [i, path] of ['/a', '/iconic', '/b'].entries()) {
    if (i) await send('new')
    await send('navigate', { text: `${base}${path}` })
    await until(async () => (await titles()).split(',').length === i + 1 && (await activeTitle()) !== 'Новая вкладка')
  }
  await until(async () => (await titles()) === 'A,Iconic,B')
  const tabId = (title) => inUi(`+[...document.querySelectorAll('.tab')].find(t => t.querySelector('.name span:last-child').textContent === ${JSON.stringify(title)}).dataset.tab`)
  const [a, iconic, b] = [await tabId('A'), await tabId('Iconic'), await tabId('B')]
  const split = (action, more = {}) => send('split', { action, ...more })
  const panes = () => inUi(`document.querySelectorAll('.pane').length`)
  const area = async (path) => {
    const page = await site(path)
    return page ? evaluate(page, `({ w: innerWidth, h: innerHeight, seen: document.visibilityState === 'visible' })`) : null
  }
  const seen = async (...paths) => (await Promise.all(['/a', '/iconic', '/b'].map(async (p) => ((await area(p))?.seen ? p : '')))).filter(Boolean).join() === paths.join()
  await send('activate', { id: a })
  await until(async () => !!(await area('/a'))?.seen)
  const whole = await area('/a')
  await split('add', { id: iconic })
  check('две вкладки рядом, обе на экране', await until(async () => (await panes()) === 2 && (await seen('/a', '/iconic'))), `${await panes()}`)
  const half = async (path) => Math.abs((await area(path)).w - whole.w / 2) < 20
  check('страницы делят ширину пополам', await until(async () => (await half('/a')) && (await half('/iconic'))), JSON.stringify([whole, await area('/a'), await area('/iconic')]))
  const focused = () => inUi(`+document.querySelector('.pane.focused')?.dataset.pane`)
  check('главная часть в рамке, адрес — её', (await focused()) === a && (await state()).address === `${base}/a`, `${await focused()} ${(await state()).address}`)
  await send('testFocus', { id: iconic })
  check('щелчок по другой странице делает главной её часть', await until(async () => (await focused()) === iconic && (await state()).address === `${base}/iconic`), `${await focused()} ${(await state()).address}`)
  await inUi(`document.querySelector('.pane[data-pane="${a}"] .title').click()`)
  check('и щелчок по заголовку части тоже', await until(async () => (await focused()) === a), `${await focused()}`)
  check('вкладки в просмотре отмечены в ряду', (await inUi(`document.querySelectorAll('.tab.parted').length`)) === 2)
  await send('activate', { id: b })
  check('вкладка вне просмотра — на весь экран одна', await until(async () => (await panes()) === 0 && (await seen('/b'))), `${await panes()}`)
  await send('activate', { id: iconic })
  check('вернулись — просмотр на месте', await until(async () => (await panes()) === 2 && (await seen('/a', '/iconic'))))
  await inUi(`document.querySelector('.pane .turn').click()`)
  const stacked = async (path) => Math.abs((await area(path)).w - whole.w) < 20 && (await area(path)).h < whole.h / 2
  check('друг под другом', await until(async () => (await stacked('/a')) && (await stacked('/iconic'))), JSON.stringify([await area('/a'), await area('/iconic')]))
  await inUi(`document.querySelector('.pane .turn').click()`)
  await until(async () => (await half('/a')) && (await inUi(`!!document.querySelector('.line.down')`)))
  const pullLine = () => inUi(`(() => { const line = document.querySelector('.line'), r = document.querySelector('.parts').getBoundingClientRect()
    const fire = (type, x) => line.dispatchEvent(new PointerEvent(type, { bubbles: true, button: 0, buttons: 1, clientX: x, clientY: r.top + 100, pointerId: 1 }))
    fire('pointerdown', r.left + r.width / 2); fire('pointermove', r.left + r.width * 0.7); fire('pointerup', r.left + r.width * 0.7) })()`)
  await pullLine()
  check('граница тянется мышью', await until(async () => (await area('/a')).w > whole.w * 0.65 && (await area('/iconic')).w < whole.w * 0.35), JSON.stringify([await area('/a'), await area('/iconic')]))
  await send('testFocus', { id: iconic })
  await until(async () => (await focused()) === iconic)
  await send('testFullscreen', { on: true })
  check('видео на весь экран занимает его целиком', await until(async () => (await panes()) === 0 && (await area('/iconic')).w >= whole.w && !(await area('/a')).seen), JSON.stringify([await area('/a'), await area('/iconic')]))
  await send('testFullscreen', { on: false })
  check('и просмотр возвращается', await until(async () => (await panes()) === 2 && (await seen('/a', '/iconic'))))
  await send('panel', { kind: 'settings' })
  check('боковая панель сжимает обе части', await until(async () => (await area('/a')).w + (await area('/iconic')).w < whole.w - 200), JSON.stringify([await area('/a'), await area('/iconic')]))
  await send('panel')
  // Поделённый экран не должен гонять сообщения по кругу.
  await inUi(`window.__states = 0; chrome.webview.addEventListener('message', () => __states++)`)
  await sleep(3000)
  check('в покое поделённый экран ничего не пересчитывает', (await inUi('__states')) < 5, `${await inUi('__states')}`)
  await split('add', { id: b })
  check('третья часть', await until(async () => (await panes()) === 3 && (await seen('/a', '/iconic', '/b'))), `${await panes()}`)
  await split('new')
  check('четвёртая — пустая, сетка 2×2 с быстрым доступом внутри', await until(async () => (await panes()) === 4 && (await inUi(`!!document.querySelector('.pane.focused .dial') && !document.querySelector('.pane .turn')`)) && (await half('/a'))), `${await panes()} ${JSON.stringify(await area('/a'))}`)
  await split('new')
  await sleep(500)
  check('пятой части не бывает', (await panes()) === 4 && (await state()).tabs.length === 4 && /четыр/.test((await state()).notice), `${await panes()} ${(await state()).notice}`)
  await send('navigate', { text: `${base}/form` })
  check('сайт открывается в своей части', await until(async () => { const s = await area('/form'); return s && Math.abs(s.w - whole.w / 2) < 20 && s.h < whole.h / 2 }), JSON.stringify(await area('/form')))
  await inUi(`document.querySelector('.pane.focused .leave').click()`)
  check('крестик главной части убирает только её, вкладка остаётся', await until(async () => (await panes()) === 3 && (await state()).tabs.length === 4 && !(await area('/form'))?.seen), `${await panes()} ${await titles()}`)
  await send('close', { id: b })
  check('закрытая часть уходит, остальные на экране', await until(async () => (await panes()) === 2 && (await seen('/a', '/iconic'))), `${await panes()}`)
  await inUi(`document.querySelector('.tabs .groups .add').click()`)
  check('в другой группе экран не поделён', await until(async () => (await panes()) === 0 && (await titles()) === 'Новая вкладка' && !(await area('/a'))), `${await panes()}`)
  await inUi(`document.querySelector('.groups .pick').click()`)
  check('вернулись в группу — снова две части', await until(async () => (await panes()) === 2 && (await seen('/a', '/iconic'))), `${await panes()}`)
  await split('stack', { on: true })
  await until(async () => stacked('/a'))
  await quit()
  await start(splitDir, '--timers=3,8')
  check('просмотр переживает перезапуск', await until(async () => (await panes()) === 2 && (await stacked('/a')) && (await stacked('/iconic'))), `${await panes()} ${JSON.stringify(await area('/a'))}`)
  // Третья вкладка, не показанная, должна уснуть и выгрузиться, а обе части — нет.
  await send('new')
  await send('navigate', { text: `${base}/b` })
  await until(async () => !!(await area('/b')))
  await send('activate', { id: await tabId('A') })
  check('не показанная выгружается', await until(async () => !(await area('/b')), 30000))
  await sleep(4000)
  check('обе части не усыпляются', (await seen('/a', '/iconic')) && (await inUi(`document.querySelectorAll('.tab.parted:not(.idle)').length`)) === 2)
  await split('end')
  check('просмотр закрывается, вкладки остаются', await until(async () => (await panes()) === 0 && (await state()).tabs.length === 4 && (await seen('/a'))), `${await panes()} ${await titles()}`)
  await quit()

  // Инструменты разработчика открываются только настоящим окном: запускаем на отдельном, невидимом рабочем столе.
  {
    const desk = spawn('pwsh', ['-NoProfile', '-File', join(import.meta.dirname, 'desktop.ps1')], {
      env: { ...process.env, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--mute-audio --remote-debugging-port=${PORT}` },
      stdio: ['pipe', 'pipe', 'inherit'],
      windowsHide: true,
    })
    let buffer = ''
    const waiting = []
    desk.stdout.on('data', (out) => {
      buffer += out
      for (let at; (at = buffer.indexOf('\n')) >= 0; buffer = buffer.slice(at + 1)) waiting.shift()?.(buffer.slice(0, at).trim())
    })
    const answer = () => new Promise((ok) => waiting.push(ok))
    const ask = (command) => {
      const reply = answer()
      desk.stdin.write(command + '\n')
      return reply
    }
    let pid = 0
    const alive = () => {
      try {
        return process.kill(pid, 0)
      } catch {
        return false
      }
    }
    try {
      check('невидимый рабочий стол создан', (await answer()) === 'ready')
      pid = +(await ask(`run "${exe}" "--data-dir=${join(data, 'devtools')}" "--update-url=${base}/release" "${base}/a"`))
      await until(async () => (await activeTitle()) === 'A', 20000)
      await send('set', { key: 'auto_update', value: 'off' })
      await ready(join(data, 'devtools'))
      const list = async (parent = 0) => JSON.parse(await ask(`list ${parent}`))
      const main = async () => (await list()).find((w) => w.pid === pid && w.cls.startsWith('miniweb-'))
      const tools = async () => (await list()).filter((w) => w.cls === 'Chrome_WidgetWin_1' && w.title.startsWith('DevTools'))
      // Самое левое из больших окон движка — страница (боковая панель правее).
      const host = async () => (await list((await main()).h)).filter((w) => w.cls === 'Chrome_WidgetWin_0' && w.visible && w.rect[3] - w.rect[1] > 200).sort((a, b) => a.rect[0] - b.rect[0])[0]
      const full = async () => (await inner()) === (await inUi('innerWidth'))
      const inner = async () => evaluate(await site('/a'), 'innerWidth')
      const near = (a, b, by = 3) => Math.abs(a - b) <= by
      // Окно стоит вплотную справа от страницы и доходит до края главного.
      const docked = async () => {
        const [m, p, [d]] = [await main(), await host(), await tools()]
        return !!d && d.visible && d.owner === m.h && !(d.ex & 0x40000) && near(d.frame[0], p.rect[2]) && near(d.frame[1], p.rect[1]) && near(d.frame[3], p.rect[3]) && near(d.frame[2], m.frame[2], 12)
      }
      const where = async () => JSON.stringify([await main(), await host(), await tools()])
      const whole = await inner()
      await send('devtools')
      check('инструменты разработчика встают справа от страницы, принадлежат окну, без кнопки на панели задач', await until(docked), await where())
      check('страница при этом сужается', await until(async () => (await inner()) < whole * 0.75), `${whole} ${await inner()}`)
      check('кнопка на панели нажата', await until(() => inUi(`!!document.querySelector('.bar .inspect.pressed')`)))
      let m = await main()
      const [x, y, w, h] = [m.rect[0], m.rect[1], m.rect[2] - m.rect[0], m.rect[3] - m.rect[1]]
      await ask(`place ${m.h} ${x + 60} ${y + 40} ${w} ${h}`)
      check('едут вместе с окном', await until(docked), await where())
      await ask(`place ${m.h} ${x} ${y} ${w + 120} ${h + 60}`)
      check('и меняют размер вместе с ним', await until(docked), await where())
      await ask(`show ${m.h} 3`)
      check('развёрнутое окно: всё так же вплотную', await until(async () => (await docked()) && (await main()).rect[2] - (await main()).rect[0] > w + 120), await where())
      await ask(`show ${m.h} 9`)
      await until(docked)
      await ask(`show ${m.h} 6`)
      check('свернули окно — пропали вместе с ним', await until(async () => (await main()).iconic && !(await tools())[0]?.visible), await where())
      await ask(`show ${m.h} 9`)
      check('развернули — вернулись на место', await until(docked), await where())
      await send('new')
      await send('navigate', { text: `${base}/b` })
      check('на другой вкладке их нет, страница во всю ширину', await until(async () => !(await tools())[0]?.visible && (await evaluate(await site('/b'), 'innerWidth')) === (await inUi('innerWidth'))), await where())
      await send('activate', { id: 1 })
      check('вернулись на вкладку — они на месте', await until(docked), await where())
      await send('panel', { kind: 'overview' })
      check('под обзором вкладок они не мешают', await until(async () => !(await tools())[0]?.visible), await where())
      await send('panel')
      check('и возвращаются после него', await until(docked), await where())
      await send('panel', { kind: 'settings' })
      check('рядом с боковой панелью помещаются обе', await until(async () => {
        const [p, [d], m] = [await host(), await tools(), await main()]
        return d?.visible && near(d.frame[0], p.rect[2]) && d.frame[2] < m.frame[2] - 200
      }), await where())
      await send('panel')
      await until(docked)
      await ask(`post ${(await tools())[0].h} 16 0 0`)
      check('закрыли крестиком — ширина страницы вернулась', await until(async () => !(await tools()).length && (await full())), `${await inner()} ${await where()}`)
      // Настоящая клавиша на странице: WM_KEYDOWN F12.
      const press12 = async () => {
        const target = (await list((await host()).h)).find((c) => c.cls === 'Chrome_RenderWidgetHostHWND')
        await ask(`post ${target.h} 256 123 0`)
      }
      await press12()
      check('открытые клавишей F12 встают так же', await until(docked), await where())
      await send('devtools')
      check('и кнопка их закрывает', await until(async () => !(await tools()).length && (await full())), await where())
      await send('set', { key: 'devtools', value: 'window' })
      await send('devtools')
      check('настройка «отдельным окном»: не приставляются, страница не сужается', await until(async () => {
        const [d] = await tools()
        return d?.visible && d.owner === 0
      }) && (await full()), await where())
      await send('set', { key: 'devtools', value: 'right' })
      check('выбрали «справа» — открытое окно переезжает', await until(docked), await where())
      await ask(`post ${(await main()).h} 16 0 0`)
      check('окно с инструментами закрывается целиком', await until(async () => !alive()))
    } finally {
      if (pid && alive()) execFileSync('taskkill', ['/F', '/T', '/PID', String(pid)], { stdio: 'ignore' })
      desk.stdin.end('exit\n')
      await until(async () => !(await targets().then(() => true).catch(() => false)))
    }
  }

  // Значок звука на вкладке.
  silent = true
  await start(`--data-dir=${join(data, 'sound')}`)
  await ready(join(data, 'sound'))
  await send('navigate', { text: `${base}/tone` })
  await until(async () => (await activeTitle()) === 'Tone')
  await evaluate(await site('/tone'), `document.querySelector('audio').play().then(() => 1)`)
  const sound = () => inUi(`(b => b ? (b.classList.contains('muted') ? 'muted' : 'playing') : 'нет')(document.querySelector('.tab .sound'))`)
  check('играющая вкладка со значком звука', await until(async () => (await sound()) === 'playing', 20000), await sound())
  const corner = () => inUi(`getComputedStyle(document.querySelector('.tab .sound')).position`)
  check('на широкой вкладке это кнопка в ряду', (await corner()) === 'static' || (await corner()) === 'relative', await corner())
  const toneId = await inUi(`+document.querySelector('.tab').dataset.tab`)
  await inUi(`document.querySelector('.tab .sound').click()`)
  check('нажатие выключает звук', await until(async () => (await sound()) === 'muted' && (await evaluate(await site('/tone'), 'window.__muted')) === true), await sound())
  await send('set', { key: 'tabs', value: 'left' })
  check('в колонке значков — кружок в углу', await until(async () => (await corner()) === 'absolute' && (await sound()) === 'muted'), await corner())
  await send('set', { key: 'tabs', value: 'top' })
  await inUi(`document.querySelector('.tab .sound').click()`)
  check('и включает обратно', await until(async () => (await sound()) === 'playing' && (await evaluate(await site('/tone'), 'window.__muted')) === false), await sound())
  await send('tabAction', { id: toneId, action: 'mute' })
  check('то же из меню вкладки', await until(async () => (await sound()) === 'muted'), await sound())
  await send('new')
  for (let i = 0; i < 14; i++) await send('new')
  check('на узкой вкладке — тоже кружок', await until(async () => (await corner()) === 'absolute'), await corner())
  await quit()
  silent = false

  // Крупные кнопки под палец и узкий вид, как на телефоне.
  await start(`--data-dir=${join(data, 'narrow')}`)
  await ready(join(data, 'narrow'))
  await send('navigate', { text: `${base}/a` })
  await until(async () => (await activeTitle()) === 'A')
  const sizes = () => inUi(`[innerWidth, document.querySelector('.tabs')?.offsetHeight ?? 0, document.querySelector('.bar').offsetHeight, document.querySelector('.page').offsetTop].join()`)
  const usual = await sizes()
  check('обычные размеры: ряд 34, панель 38', usual.endsWith(',34,38,72'), usual)
  await send('set', { key: 'touch', value: 'on' })
  check('крупные кнопки: ряд и панель выше, страница ниже', await until(async () => (await sizes()).endsWith(',50,52,102') && (await inUi(`document.querySelector('.bar .overview').offsetHeight`)) === 42), await sizes())
  await send('set', { key: 'touch', value: 'off' })
  check('и обратно', await until(async () => (await sizes()) === usual), await sizes())
  await send('set', { key: 'narrow', value: 'on' })
  const phone = () => inUi(`!!document.querySelector('.bar.phone') && !document.querySelector('.tabs') && !!document.querySelector('.phonetop')`)
  check('узкий вид: сверху имя сайта, снизу панель, ряда вкладок нет', await until(phone))
  check('имя сайта сверху', (await inUi(`document.querySelector('.phonetop .site').textContent.trim()`)) === new URL(base).host)
  check('страница между верхней строкой и нижней панелью', await until(() => inUi(`(() => { const p = document.querySelector('.page').getBoundingClientRect(), b = document.querySelector('.bar.phone').getBoundingClientRect(); return Math.abs(p.top - 48) < 1 && Math.abs(p.bottom - b.top) < 1 && Math.abs(b.bottom - innerHeight) < 1 })()`)))
  check('кнопки под палец', (await inUi(`[...document.querySelectorAll('.phone nav button')].map(b => b.offsetHeight).join()`)) === '44,44,44,44,44,44')
  await inUi(`document.querySelector('.phone .others').click()`)
  check('в «Ещё» остальные кнопки панели', await until(() => inUi(`['.star', '.past', '.loads', '.parallel', '.gear'].every(s => document.querySelector('.bar.phone ' + s)) && !!document.querySelector('.phone .more .past')`)))
  await inUi(`document.querySelector('.phone .more .past').click()`)
  check('панель открывается на всю ширину', await until(async () => !!(await side()) && (await inSide(`innerWidth`)) === (await inUi(`innerWidth`))), `${await inUi(`innerWidth`)}`)
  await send('panel')
  await until(async () => !(await side()))
  await inUi(`document.querySelector('.phonetop .chip').click()`)
  check('по номеру группы — список вкладок', await until(() => inSide(`!!document.querySelector('li.tab')`)))
  await send('panel')
  await until(async () => !(await side()))
  await send('set', { key: 'narrow', value: 'auto' })
  check('вернули «Сам»: окно широкое, вид обычный', await until(async () => !(await phone()) && (await sizes()) === usual), await sizes())
  const resize = (w, h) => execFileSync('pwsh', ['-NoProfile', '-File', join(import.meta.dirname, 'resize.ps1'), String(proc.pid), String(w), String(h)])
  resize(420, 700)
  check('окно стало узким — узкий вид сам', await until(phone), await sizes())
  resize(1100, 700)
  check('расширили — снова обычный', await until(async () => !(await phone())), await sizes())
  // Обычный вид в тесном окне: лишние кнопки под «»», кнопки окна на месте.
  resize(660, 700)
  const bar = () => inUi(`(() => { const b = document.querySelector('.bar'), top = (q) => b.querySelector(q)?.offsetTop; return JSON.stringify([b.offsetHeight, !!b.querySelector('.spill'), top('.window') ?? 0, top('.gear')]) })()`)
  const folded = async () => { const [h, spill, win, last] = JSON.parse(await bar()); return h === 38 && spill && win === 0 && last > 30 }
  check('тесное окно: кнопки под «»», окно закрывается', await until(folded), await bar())
  // Долгое нажатие и протяжка по кнопке не нажимают её; само окно скрытая проверка не двигает.
  const pull = (dx) => inUi(`(() => { const b = document.querySelector('.spill'); const e = (type, x) => new PointerEvent(type, { bubbles: true, button: 0, pointerType: 'mouse', clientX: x, clientY: 10 }); b.dispatchEvent(e('pointerdown', 100)); b.dispatchEvent(e('pointermove', 100 + ${dx})); b.dispatchEvent(e('pointerup', 100 + ${dx})); b.dispatchEvent(new MouseEvent('click', { bubbles: true, detail: 1 })) })()`)
  await pull(40)
  await sleep(500)
  check('потянули за кнопку — она не сработала', await until(folded), await bar())
  // Само меню Windows в скрытом окне не показать: смотрим, что в него уходит, и выбираем пункт за человека.
  let menuIcons = false
  const moreList = async () => {
    const got = await inUi(`new Promise((ok) => { const w = chrome.webview, real = w.postMessage; const done = (v) => { w.postMessage = real; ok(v) }; w.postMessage = (m) => { if (m.cmd === 'moreMenu') done({ titles: m.items.map((i) => i.title), drawn: m.items.every((i) => i.icon.length === m.size * m.size && i.icon.some((a) => a > 200)) }) }; document.querySelector('.spill').click(); setTimeout(() => done({ titles: [], drawn: false }), 4000) })`)
    menuIcons = got.drawn
    return got.titles
  }
  const pick = async (title) => { const at = (await moreList()).indexOf(title); await inUi(`dispatchEvent(new CustomEvent('morepick', { detail: ${at + 1} }))`); return at >= 0 }
  check('«⋯» перечисляет остальные списком', (await moreList()).includes('Настройки'), `${await moreList()}`)
  check('у каждого пункта списка нарисован значок', menuIcons)
  check('и панель не растёт', await until(folded), await bar())
  check('пункт списка нажимает кнопку', (await pick('Настройки')) && (await until(async () => !!(await side()))), `${await moreList()}`)
  await send('panel')
  await until(async () => !(await side()))
  // Редко нужные кнопки под «⋯»: выбираются в настройках, и в широком окне тоже.
  resize(1100, 700)
  const under = () => inUi(`(() => { const b = document.querySelector('.bar'), x = b.querySelector('.extras'); return JSON.stringify([b.offsetHeight, !!b.querySelector('.spill'), x ? x.querySelectorAll('button').length : 0, !!x && getComputedStyle(x).visibility === 'visible', [...b.querySelectorAll(':scope > .item .past')].length]) })()`)
  const is = (want) => until(async () => (await under()) === JSON.stringify(want))
  await send('toolPlace', { id: 'history', place: 'more' })
  check('кнопка ушла под «⋯», панель той же высоты', await is([38, true, 1, false, 0]), await under())
  check('в списке «⋯» — убранная', (await moreList()).join() === 'История', `${await moreList()}`)
  await pick('История')
  check('она работает, панель той же высоты', (await until(() => inSide(`document.querySelector('h2')?.textContent.includes('История')`).catch(() => false))) && (await is([38, true, 1, false, 0])), await under())
  await send('panel', { kind: 'settings' })
  check('в настройках видно, где кнопка', await until(() => inSide(`document.querySelector('[data-place=history]')?.value === 'more'`).catch(() => false)))
  await inSide(`(() => { const s = document.querySelector('[data-place=history]'); s.value = 'bar'; s.dispatchEvent(new Event('change', { bubbles: true })) })()`)
  check('из настроек вернули на панель', await is([38, false, 0, false, 1]), await under())
  // Разделы настроек: на первом экране список, внутри — только своё, поиск находит из любого.
  const shownSettings = () => inSide(`['#appearance', '#backup', '#level', 'nav'].map((q) => +!!document.querySelector(q)?.closest('[data-sec]')?.offsetParent).join('')`)
  check('на первом экране только список разделов', await until(async () => (await shownSettings()) === '0001'), await shownSettings())
  await clickSide('[data-go=view]')
  check('в разделе только его настройки', await until(async () => (await shownSettings()) === '1000'), await shownSettings())
  const headTop = () => inSide(`(m => { m.scrollTop = 500; return [m.scrollTop > 0, Math.round(document.getElementById('settings-back').getBoundingClientRect().top)].join() })(document.querySelector('main'))`)
  await clickSide('#settings-back')
  await clickSide('[data-go=panels]')
  check('кнопка «Настройки» не уезжает при прокрутке', await until(async () => /^true,\d$|^true,1\d$/.test(await headTop())), await headTop())
  await clickSide('#settings-back')
  await inSide(`(e => { e.value = 'реклам'; e.dispatchEvent(new Event('input', { bubbles: true })) })(document.getElementById('settings-find'))`)
  check('поиск находит настройку из раздела', await until(async () => (await shownSettings()) === '0010'), await shownSettings())
  await send('panel')
  await until(async () => !(await side()))
  // Край скрытых вкладок над самой панелью (новая вкладка, параллельный просмотр): панель сообщает о мыши сама.
  await send('set', { key: 'tabs', value: 'hidden' })
  await until(() => inUi(`!!document.querySelector('.page.edge')`))
  // Панель во всё окно: на пустой вкладке.
  await send('new')
  await until(async () => (await inUi(`innerHeight`)) > 300)
  const edged = (x) => inUi(`(() => { const sent = [], w = chrome.webview, real = w.postMessage; w.postMessage = (m) => sent.push(m.cmd); dispatchEvent(new PointerEvent('pointermove', { clientX: ${x}, clientY: innerHeight / 2 })); w.postMessage = real; return sent.join() })()`)
  check('мышь у края панели замечается', (await edged(1)) === 'edge' && (await edged(40)) === '', `${await edged(1)}`)
  await quit()

  // Расширение панелей справа.
  const wideDir = `--data-dir=${join(data, 'wide')}`
  await start(wideDir)
  await ready(join(data, 'wide'))
  await send('navigate', { text: `${base}/a` })
  await until(async () => (await activeTitle()) === 'A')
  const paneWidth = () => inSide(`innerWidth`)
  const pageWidth = () => inUi(`document.querySelector('.page').offsetWidth`)
  const fullPage = await pageWidth()
  await send('panel', { kind: 'settings' })
  check('панель обычной ширины', await until(async () => (await paneWidth()) === 264 && (await pageWidth()) === fullPage - 264), `${await paneWidth()} ${await pageWidth()} ${fullPage}`)
  const closeSpot = () => inSide(`JSON.stringify((b => [innerWidth - b.right, b.top])(document.getElementById('panel-close').getBoundingClientRect()))`)
  const spotAt = await closeSpot()
  await clickSide('#panel-wide')
  check('расширенная в полтора раза, страница подвинулась', await until(async () => (await paneWidth()) === 396 && (await pageWidth()) === fullPage - 396), `${await paneWidth()} ${await pageWidth()}`)
  for (const kind of ['history', 'downloads', 'bookmarks', 'blocker', 'passwords']) {
    await send('panel', { kind })
    check(`ширина та же и кнопки на месте: ${kind}`, await until(async () => (await paneWidth()) === 396 && (await closeSpot()) === spotAt), `${await paneWidth()} ${await closeSpot()} ${spotAt}`)
  }
  await quit()
  await start(wideDir)
  await send('panel', { kind: 'history' })
  check('после перезапуска осталась широкой', await until(async () => (await paneWidth()) === 396))
  execFileSync('pwsh', ['-NoProfile', '-File', join(import.meta.dirname, 'resize.ps1'), String(proc.pid), '660', '700'])
  const capped = async () => { const w = await inUi(`innerWidth`), p = await paneWidth(); return w < 660 && p < 396 && Math.abs(p - w * 0.6) < 2 && Math.abs((await pageWidth()) + p - w) < 2 }
  check('в небольшом окне панель не больше шести десятых', await until(capped), `${await inUi(`innerWidth`)} ${await paneWidth()} ${await pageWidth()}`)
  execFileSync('pwsh', ['-NoProfile', '-File', join(import.meta.dirname, 'resize.ps1'), String(proc.pid), '1100', '700'])
  await clickSide('#panel-wide')
  check('и обратно обычная', await until(async () => (await paneWidth()) === 264), `${await paneWidth()}`)
  const barHeight = () => inUi(`document.querySelector('.bar').offsetHeight`)
  await send('set', { key: 'ui_scale', value: '125' })
  check('масштаб 125 %: панель и строка адреса крупнее', await until(async () => (await paneWidth()) === 312 && (await barHeight()) === 48), `${await paneWidth()} ${await barHeight()}`)
  await send('set', { key: 'ui_scale', value: '100' })
  check('масштаб 100 %: как было', await until(async () => (await paneWidth()) === 264 && (await barHeight()) === 38), `${await paneWidth()} ${await barHeight()}`)
  await clickSide('#panel-close')
  check('крестик закрывает панель', await until(async () => !(await side()) && (await pageWidth()) === Math.round(await inUi(`innerWidth`))))
  await quit()

  // Кнопка «Картинка в картинке».
  await start(`--data-dir=${join(data, 'pip')}`)
  await ready(join(data, 'pip'))
  const pipButton = () => inUi(`!!document.querySelector('.bar .pip')`)
  await send('navigate', { text: `${base}/a` })
  await until(async () => (await activeTitle()) === 'A')
  check('на странице без видео кнопки нет', (await pipButton()) === false)
  await send('navigate', { text: `${base}/clip` })
  check('есть видео — кнопка справа от адреса', await until(async () => (await pipButton()) === true && (await inUi(`document.querySelector('.bar .pip').getBoundingClientRect().left >= document.querySelector('.bar form').getBoundingClientRect().right`))), `${await pipButton()}`)
  await inUi(`document.querySelector('.bar .pip').click()`)
  check('нажатие доходит до видео', await until(async () => (await evaluate(await site('/clip'), `document.getElementById('v').dataset.miniwebPip`)) === '1'))
  await send('navigate', { text: `${base}/a` })
  check('ушли со страницы — кнопка пропала', await until(async () => (await activeTitle()) === 'A' && (await pipButton()) === false))
  await quit()

  // Закреплённые вкладки.
  const pinDir = `--data-dir=${join(data, 'pinned')}`
  await start(pinDir)
  await ready(join(data, 'pinned'))
  await send('navigate', { text: `${base}/a` })
  await until(async () => (await activeTitle()) === 'A')
  for (const [path, title] of [['/b', 'B'], ['/iconic', 'Iconic']]) {
    await send('new')
    await send('navigate', { text: base + path })
    await until(async () => (await activeTitle()) === title)
  }
  const pinIds = () => inUi(`[...document.querySelectorAll('.tab')].map(t => +t.dataset.tab)`)
  const pinned = () => inUi(`[...document.querySelectorAll('.tab')].map(t => t.classList.contains('pinned') ? 'p' : 'o').join('')`)
  const [idA, idB, idI] = await pinIds()
  await send('tabAction', { id: idI, action: 'lock' })
  check('закреплённая встаёт первой, без крестика и без названия', await until(async () => (await titles()) === 'Iconic,A,B' && (await pinned()) === 'poo' && (await inUi(`(t => !t.querySelector('.x') && getComputedStyle(t.querySelector('.name span:last-child')).display === 'none' && t.getBoundingClientRect().width < 45)(document.querySelector('.tab.pinned'))`))), `${await titles()} ${await pinned()}`)
  await send('close', { id: idI })
  check('закрыть её нельзя, о причине сказано', await until(async () => (await state()).notice.includes('закреплена')) && (await titles()) === 'Iconic,A,B', (await state()).notice)
  await send('tabAction', { id: idA, action: 'others' })
  check('«Закрыть остальные» её пропускает', await until(async () => (await titles()) === 'Iconic,A'), await titles())
  await send('moveTab', { id: idA, to: 0 })
  await sleep(400)
  check('обычную вперёд закреплённой не поставить', (await titles()) === 'Iconic,A', await titles())
  await send('set', { key: 'tabs', value: 'left' })
  await send('set', { key: 'tabs_width', value: '220' })
  check('в широкой колонке значок сверху, вкладка во всю ширину под ним', await until(() => inUi(`(() => { const [p, t] = [...document.querySelectorAll('.tab')].map(e => e.getBoundingClientRect()); return !!t && p.width === 34 && t.width > 180 && t.top > p.bottom })()`)))
  await send('set', { key: 'tabs', value: 'top' })
  await inUi(`document.querySelector('.tabs .groups .add').click()`)
  await until(async () => (await titles()) === 'Новая вкладка')
  check('в другой группе чужой закреплённой нет', (await pinned()) === 'o')
  await inUi(`document.querySelector('.groups .pick').click()`)
  await until(async () => (await titles()) === 'Iconic,A')
  await quit()
  await start(pinDir)
  check('после перезапуска на месте и закреплена', await until(async () => (await titles()) === 'Iconic,A' && (await pinned()) === 'po'), `${await titles()} ${await pinned()}`)
  await send('tabAction', { id: (await pinIds())[0], action: 'lock' })
  check('открепили — крестик вернулся', await until(async () => (await pinned()) === 'oo' && (await inUi(`document.querySelectorAll('.tab .x').length`)) === 2), await pinned())
  await quit()

  // Сроки в секундах вместо минут.
  await start('--timers=5,25')
  // «Никогда»: вкладка не засыпает и по прошествии срока.
  await send('panel', { kind: 'settings' })
  check('по умолчанию — как сейчас, со сроками этого компьютера', await until(async () => (await inSide(`document.querySelector('#sleep-after [aria-pressed="true"]')?.textContent`)) === 'Как сейчас' && /через \d+ мин/.test(await inSide(`document.getElementById('sleep-note').textContent`))))
  await clickSide('#sleep-after [data-choice="never"]')
  await send('panel')
  await send('new')
  await send('navigate', { text: `${base}/b` })
  await until(async () => (await activeTitle()) === 'B')
  const watched = await inUi(`+document.querySelector('.tab.active').dataset.tab`)
  await send('new')
  await sleep(18000)
  const asleep = () => inUi(`document.querySelector('.tab[data-tab="${watched}"]').classList.contains('idle')`)
  check('«никогда»: вкладка не засыпает', (await asleep()) === false)
  await send('set', { key: 'sleep_after', value: '15' })
  await sleep(15000)
  check('«15 минут»: раньше срока не засыпает', (await asleep()) === false)
  await send('set', { key: 'sleep_after', value: 'auto' })
  check('вернули «как сейчас» — засыпает', await until(async () => (await asleep()) === true, 30000))
  await send('close', { id: watched })
  await send('new')
  // Вкладка уже на этой странице: ждём новый документ, иначе набранное пропадёт при перезагрузке.
  await evaluate(await site('/form'), 'window.old = true').catch(() => {})
  await send('navigate', { text: `${base}/form` })
  const typeInto = async (path, id, property, text) =>
    until(async () => (await evaluate(await site(path), `(() => { const e = document.getElementById('${id}'); if (window.old || document.readyState !== 'complete' || !e) return ''; return e.${property} = '${text}' })()`)) === text)
  check('в форму набрано', await typeInto('/form', 'f', 'value', 'набрано'))
  // Набранное в редактируемом блоке (как письмо в почте) — тоже черновик.
  await send('new')
  await send('navigate', { text: `${base}/draft` })
  check('в редактор набрано', await typeInto('/draft', 'd', 'textContent', 'письмо'))
  // Отмеченный сайт не засыпает: тот же сервер под другим именем.
  await send('new')
  await send('navigate', { text: `${base.replace('127.0.0.1', 'localhost')}/b` })
  await until(async () => (await activeTitle()) === 'B')
  await send('awake', { on: true })
  // Приватная может уснуть, но не выгружается: иначе пропал бы вход на сайт.
  await send('newPrivate')
  await send('navigate', { text: `${base}/private-asleep` })
  await until(async () => (await activeTitle()) === 'Asleep')
  await send('new')
  await send('navigate', { text: `${base}/a` })
  await until(async () => !!(await site('/a')))
  check('неактивная вкладка засыпает', await until(async () => (await state()).tabs[2].idle, 30000))
  check('уснувшая потом выгружается', await until(async () => !(await site('/b')) && !!(await site('/a')), 60000))
  await sleep(12000)
  check('приватная не выгружается', !!(await site('/private-asleep')))
  check('с набранным в форме не выгружается', !!(await site('/form')))
  check('с черновиком в редакторе не выгружается', !!(await site('/draft')))
  check('отмеченный «не усыплять» остаётся', (await targets()).some((t) => t.url === `${base.replace('127.0.0.1', 'localhost')}/b`))
  await send('activate', { id: 1 })
  check('выгруженная восстанавливается', await until(async () => (await activeTitle()) === 'A'))
  await send('window', { action: 'close' })
  check('кнопка закрытия выходит из браузера', await gone())
} catch (error) {
  // Без этого упавшая на полпути проверка сообщала бы, что всё прошло.
  check('проверки дошли до конца', false, error.stack ?? `${error.type} ${error.message}`)
  console.log(error, new Error().stack)
} finally {
  check('проверки не отняли клавиатуру у других программ', watcher.exitCode === null)
  watcher.kill()
  try {
    await kill()
  } catch {}
  server.close()
  try {
    execFileSync('reg', ['delete', `HKCU\\${registryRoot}`, '/f'], { stdio: 'ignore' })
  } catch {} // Проверка установки до реестра не дошла.
  await sleep(1000)
  try {
    rmSync(data, { recursive: true, force: true, maxRetries: 20, retryDelay: 500 })
  } catch {} // WebView2 ещё держит файлы: о папке скажем ниже.
  console.log(failed ? `Не прошло: ${failed}` : 'Всё прошло', existsSync(data) ? `(осталась папка ${data})` : '')
  process.exit(failed ? 1 : 0)
}
