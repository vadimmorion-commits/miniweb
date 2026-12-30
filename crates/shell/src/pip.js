// Есть ли на странице видео и вынесено ли оно в маленькое окно: по этому появляется кнопка на панели.
// Только сама страница, не вложенные рамки. Страница может соврать, но это лишь покажет кнопку.
(() => {
  const host = window.chrome?.webview
  if (window !== window.top || window.__miniwebPip || !host) return
  window.__miniwebPip = true
  const post = host.postMessage.bind(host)
  const on = (type, f) => document.addEventListener(type, (e) => e.target instanceof HTMLVideoElement && f(e.target), true)
  // Без картинки (только звук) выносить нечего.
  const seen = (v) => v.videoWidth && !v.disablePictureInPicture && post({ pip: 'video' })
  on('loadedmetadata', seen)
  on('resize', seen)
  on('enterpictureinpicture', () => post({ pip: 'on' }))
  on('leavepictureinpicture', () => post({ pip: 'off' }))
  const look = () => document.querySelectorAll('video').forEach((v) => v.readyState && seen(v))
  // Страница вернулась из запаса «назад»: событий загрузки видео уже не будет.
  window.addEventListener('pageshow', look)
  look()
})()
