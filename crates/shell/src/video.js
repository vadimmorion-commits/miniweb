// «Запоминать место в видео». Ставится, только когда настройка включена, и не в приватных вкладках.
// Только сама страница: видео во вложенных рамках не отслеживается.
(() => {
  const host = window.chrome?.webview
  if (window !== window.top || window.__miniwebVideo || !host) return
  window.__miniwebVideo = true
  const post = host.postMessage.bind(host)
  const send = (m) => post({ ...m, u: location.href })
  const youtube = /(^|\.)youtube\.com$/.test(location.hostname)
  const address = () => location.href.split('#')[0]
  // Адрес, при котором видео появилось: сайты меняют его на ходу, а ролик ещё прежний.
  const shownAt = new WeakMap()
  let current = null
  let goal = null
  let holding = false
  let touched = false
  let stop = 0
  let last = 0
  let reported = ''

  const usable = (v) => {
    if (!(v instanceof HTMLVideoElement) || !(v.duration >= 60) || v.duration === Infinity || (v.muted && (v.loop || v.autoplay))) return false
    if (youtube) {
      // Реклама идёт в том же проигрывателе; прямой эфир и ролик другой страницы не берём.
      const player = document.getElementById('movie_player')
      if (!player?.contains(v) || player.classList.contains('ad-showing')) return false
      const data = player.getVideoData?.()
      return !data?.isLive && data?.video_id === new URLSearchParams(location.search).get('v')
    }
    if (!shownAt.has(v)) shownAt.set(v, address())
    return shownAt.get(v) === address()
  }

  const report = (v) => {
    if (goal !== null || holding || !v || !usable(v)) return
    const t = Math.floor(v.currentTime)
    if (t >= 10 && t <= v.duration - 15) reported = address()
    // Самое начало: говорим, только если на этой странице уже что-то запоминали.
    else if (t < 10 && reported !== address()) return
    send({ video: 'at', t, d: Math.floor(v.duration) })
  }

  const done = () => {
    if (!holding) return
    holding = false
    clearTimeout(stop)
    send({ video: 'restored' })
  }

  // Вернуться на место и стоять на паузе, пока человек сам не нажмёт.
  const apply = () => {
    if (goal === null) return
    const v = [...document.querySelectorAll('video')].find((v) => v.readyState >= 1 && usable(v))
    if (!v) return
    if (goal < v.duration - 5) v.currentTime = goal
    goal = null
    current = v
    // Свой признак: `userActivation` в WebView2 бывает «да» и на только что открытой странице.
    if (touched) return send({ video: 'restored' })
    holding = v
    v.pause()
    stop = setTimeout(done, 8000)
  }

  host.addEventListener('message', (e) => {
    if (typeof e.data?.miniwebResume !== 'number') return
    goal = e.data.miniwebResume
    apply()
  })

  const on = (type, f) => document.addEventListener(type, (e) => e.target instanceof HTMLVideoElement && f(e.target), true)
  on('loadedmetadata', (v) => {
    shownAt.set(v, address())
    send({ video: 'ask' })
    apply()
  })
  on('durationchange', apply)
  on('play', (v) => {
    if (holding === v) return v.pause()
    current = v
    apply()
  })
  on('timeupdate', (v) => {
    apply()
    if ((current && v !== current) || Date.now() - last < 5000) return
    last = Date.now()
    report(v)
  })
  on('pause', (v) => v === current && report(v))
  on('seeked', (v) => v === current && report(v))
  on('ended', (v) => v === current && report(v))
  // Человек взялся сам: больше не держим.
  for (const type of ['pointerdown', 'keydown']) window.addEventListener(type, (e) => e.isTrusted && ((touched = true), done()), true)
  const leaving = () => report(current ?? [...document.querySelectorAll('video')].find(usable))
  document.addEventListener('visibilitychange', () => document.visibilityState === 'hidden' && leaving())
  window.addEventListener('pagehide', leaving)
  // Включили настройку на уже открытой странице, или видео успело загрузиться раньше нас.
  if (document.querySelector('video')) send({ video: 'ask' })
})()
