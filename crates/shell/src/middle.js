// Средняя кнопка открывает ссылку вкладкой в фоне. Само нажатие браузеру не видно: о нём говорит страница.
(() => {
  if (!window.chrome?.webview) return
  const send = window.chrome.webview.postMessage.bind(window.chrome.webview)
  addEventListener('mousedown', (e) => e.isTrusted && e.button === 1 && send('miniweb-middle'), true)
})()
