// «Не показывать Shorts» на YouTube: прячет ленты и кнопки шортов и не даёт открыть сам шорт.
(() => {
  if (!/(^|\.)youtube\.com$/.test(location.hostname)) return
  const short = 'a[href^="/shorts/"]'
  // Каждое правило отдельно: незнакомое движку не должно отменить остальные.
  const hidden = [
    'ytd-reel-shelf-renderer',
    'ytd-rich-shelf-renderer[is-shorts]',
    'ytd-rich-section-renderer:has(ytd-rich-shelf-renderer[is-shorts])',
    `grid-shelf-view-model:has(${short})`,
    ...['ytd-rich-item-renderer', 'ytd-video-renderer', 'ytd-compact-video-renderer', 'ytd-grid-video-renderer', 'yt-lockup-view-model'].map((item) => `${item}:has(${short})`),
    'ytd-guide-entry-renderer:has(a[title="Shorts"])',
    'ytd-mini-guide-entry-renderer[aria-label="Shorts"]',
    'ytd-mini-guide-entry-renderer:has(a[title="Shorts"])',
    'yt-tab-shape[tab-title="Shorts"]',
    // Вид для телефона (m.youtube.com).
    'ytm-reel-shelf-renderer',
    'ytm-shorts-lockup-view-model',
    'ytm-rich-section-renderer:has(ytm-shorts-lockup-view-model)',
    'ytm-pivot-bar-item-renderer:has(.pivot-shorts)',
  ]
  const sheet = new CSSStyleSheet()
  for (const selector of hidden) sheet.insertRule(`${selector} { display: none !important }`)
  document.adoptedStyleSheets = [...document.adoptedStyleSheets, sheet]
  const leave = () => {
    if (location.pathname.startsWith('/shorts')) location.replace('/')
  }
  // Щелчок по шорту перехватывается раньше, чем его увидит сама страница.
  addEventListener(
    'click',
    (e) => {
      if (!e.target.closest?.('a[href^="/shorts"]')) return
      e.preventDefault()
      e.stopImmediatePropagation()
    },
    true,
  )
  // YouTube меняет адрес без загрузки страницы: об этом говорят его собственные события.
  for (const event of ['yt-navigate-start', 'yt-navigate-finish', 'state-navigateend', 'popstate']) addEventListener(event, () => setTimeout(leave), true)
  leave()
})();
