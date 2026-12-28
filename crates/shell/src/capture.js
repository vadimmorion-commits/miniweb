// Сообщает браузеру, что на странице появилась форма входа и что в неё ввели при отправке.
// Только главная рамка; сайт берётся браузером, а не из сообщения.
(() => {
  if (window !== top || !window.chrome?.webview) return
  const send = window.chrome.webview.postMessage.bind(window.chrome.webview)
  const visible = (e) => e.getClientRects().length > 0
  const texty = (e) => ['text', 'email', 'tel'].includes(e.type)
  let last = ''

  const report = () => {
    const inputs = [...document.querySelectorAll('input')]
    // При смене пароля новый идёт последним.
    const secret = inputs.filter((e) => e.type === 'password' && e.value).at(-1)
    const near = secret?.form ? inputs.filter((e) => e.form === secret.form) : inputs
    const before = secret ? near.slice(0, near.indexOf(secret)) : near.filter(visible)
    // Вход в два шага: без пароля берём только явное поле имени.
    const login = before.filter((e) => texty(e) && e.value && (secret || e.type === 'email' || e.autocomplete.includes('username'))).at(-1)
    const found = { miniweb: 'login', u: login?.value ?? '', p: secret?.value ?? '' }
    const key = found.u + '\n' + found.p
    if ((found.u || found.p) && key !== last) {
      last = key
      send(found)
    }
  }
  addEventListener('submit', report, true)
  addEventListener('keydown', (e) => e.key === 'Enter' && e.target instanceof HTMLInputElement && report(), true)
  addEventListener('click', (e) => e.target.closest?.('button, input[type=submit], [role=button]') && report(), true)

  // Форма может появиться позже загрузки: о каждом виде поля говорим один раз.
  const told = {}
  const look = () => {
    for (const [kind, css] of [['password', 'input[type=password]'], ['name', 'input[autocomplete*=username]']]) {
      if (!told[kind] && [...document.querySelectorAll(css)].some(visible)) {
        told[kind] = true
        send({ miniweb: 'form' })
      }
    }
  }
  let waiting = false
  const watch = new MutationObserver(() => {
    if (told.password) return watch.disconnect()
    if (!waiting) {
      waiting = true
      setTimeout(() => {
        waiting = false
        look()
      }, 300)
    }
  })
  watch.observe(document, { subtree: true, childList: true, attributes: true, attributeFilter: ['style', 'class', 'hidden', 'type'] })
  addEventListener('DOMContentLoaded', look)
  addEventListener('load', look)
})()
