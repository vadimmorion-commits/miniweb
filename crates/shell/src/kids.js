// Детский режим на странице ролика: только проигрыватель и кнопка «назад к мультикам».
(() => {
  if (window !== window.top || !/(^|\.)youtube\.com$/.test(location.hostname)) return
  const send = (cmd) => window.chrome.webview.postMessage({ cmd })
  const sheet = new CSSStyleSheet()
  sheet.replaceSync(`
    html, body { overflow: hidden !important; background: #000 !important }
    #movie_player { position: fixed !important; inset: 0 !important; width: 100vw !important; height: 100vh !important; z-index: 2147483000 !important }
    video.html5-main-video { width: 100% !important; height: 100% !important; top: 0 !important; left: 0 !important; object-fit: contain !important }
    ytd-masthead, #secondary, #below, #chat, ytd-popup-container, .ytp-endscreen-content, .ytp-fullscreen-grid, .ytp-ce-element,
    .ytp-pause-overlay, .ytp-suggestion-set, .ytp-chrome-top, .ytp-title, .ytp-youtube-button, .ytp-share-button, .ytp-watch-later-button,
    .ytp-overflow-button, .ytp-next-button, .ytp-prev-button, .ytp-miniplayer-button, .ytp-remote-button, .ytp-size-button,
    .ytp-autonav-toggle, .ytp-fullscreen-button, .iv-branding, .ytp-paid-content-overlay, .ytp-contextmenu, .ytp-cards-button { display: none !important }
    #miniweb-back { position: fixed; top: 12px; left: 12px; z-index: 2147483646; padding: 14px 22px; border: 0; border-radius: 28px; background: #fff; color: #111; font: 600 20px system-ui; cursor: pointer }
  `)
  document.adoptedStyleSheets = [...document.adoptedStyleSheets, sheet]
  const stop = (e) => {
    e.preventDefault()
    e.stopImmediatePropagation()
  }
  // Ни ссылок, ни своего меню проигрывателя, ни клавиш «следующий ролик».
  addEventListener('click', (e) => e.target.closest?.('a') && stop(e), true)
  addEventListener('auxclick', stop, true)
  addEventListener('contextmenu', stop, true)
  addEventListener('keydown', (e) => (e.shiftKey && ['N', 'P'].includes(e.key.toUpperCase())) && stop(e), true)
  // Досмотрели — обратно к списку. Конец рекламы идёт тем же проигрывателем: он не в счёт.
  addEventListener('ended', () => !document.querySelector('.ad-showing') && send('back'), true)
  setInterval(() => {
    if (!document.body || document.getElementById('miniweb-back')) return
    const back = document.createElement('button')
    back.id = 'miniweb-back'
    back.textContent = '← Мультики'
    back.onclick = () => send('back')
    document.body.append(back)
  }, 500)
})();
