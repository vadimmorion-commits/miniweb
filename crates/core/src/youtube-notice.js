// Прячет всплывающую плашку YouTube «Відео не завантажується?» (и такие же на других языках).
// Ищем по тексту: разметка у YouTube меняется чаще, чем сама фраза.
(() => {
  const boxes = 'ytd-popup-container > *, tp-yt-paper-toast, yt-notification-action-renderer, yt-snackbar-view-model, snackbar-view-model, toast-view-model, .ytSnackbarContainer'
  const phrase = /не завантажується|не загружается|video (is )?not loading|experiencing interruptions|переб(ої|ои)|неполадки/i
  let waiting = false
  const check = () => {
    waiting = false
    for (const box of document.querySelectorAll(boxes)) {
      const hide = box.textContent.length < 200 && phrase.test(box.textContent)
      if (hide) box.style.setProperty('display', 'none', 'important')
      // Ту же рамку YouTube использует и для других сообщений: возвращаем.
      else if (box.dataset.miniwebHidden) box.style.removeProperty('display')
      if (hide) box.dataset.miniwebHidden = '1'
      else delete box.dataset.miniwebHidden
    }
  }
  new MutationObserver(() => {
    if (!waiting) {
      waiting = true
      setTimeout(check, 200)
    }
  }).observe(document, { subtree: true, childList: true, characterData: true })
})();
