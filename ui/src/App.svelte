<script lang="ts">
  import { host, send } from './host'

  type Tab = { id: number; title: string; url: string; icon: string; state: 'live' | 'sleeping' | 'unloaded'; loading: boolean }
  type State = {
    tabs: Tab[]
    active: number
    back: boolean
    forward: boolean
    zoom: number
    blocked: number
    protected: boolean | null
    notice: string
    tabsAt: 'top' | 'left' | 'right' | 'hidden'
    theme: 'system' | 'light' | 'dark'
    panel: 'settings' | 'blocker' | 'tabs' | 'passwords' | null
    keys: number
    offer: { site: string; username: string; update: boolean } | null
    bookmarked: boolean
    frame: 'tabs' | 'system'
    maximized: boolean
    tabsWidth: number
    off: string[]
  }

  let s: State = $state({ tabs: [], keys: 0, bookmarked: false, offer: null, active: 0, back: false, forward: false, zoom: 100, blocked: 0, protected: null, notice: '', frame: 'tabs', maximized: false, tabsWidth: 44, tabsAt: 'top', theme: 'system', panel: null, off: [] })

  let tab = $derived(s.tabs.find((t) => t.id === s.active))
  let typed: string | null = $state(null)
  let input: HTMLInputElement

  host.addEventListener('message', (e: MessageEvent) => {
    if (e.data.focusAddress) {
      input.focus()
      input.select()
      return
    }
    if (e.data.active !== s.active) typed = null
    s = e.data
  })
  send('ready')

  // Rust ставит страницу в свободное место: сообщаем, сколько занято с каждой стороны.
  let hole: HTMLDivElement
  function report() {
    const r = hole.getBoundingClientRect()
    send('insets', { sides: [r.left, r.top, innerWidth - r.right, innerHeight - r.bottom], scale: devicePixelRatio })
  }
  $effect(() => {
    const observer = new ResizeObserver(report)
    observer.observe(hole)
    matchMedia(`(resolution: ${devicePixelRatio}dppx)`).addEventListener('change', report)
    return () => observer.disconnect()
  })
  // Боковые вкладки: значки или ширина, выбранная мышью.
  const ICONS = 44
  let dragged: number | null = $state(null)
  let width = $derived(dragged ?? s.tabsWidth)
  let icons = $derived((s.tabsAt === 'left' || s.tabsAt === 'right') && width <= ICONS)
  const fit = (w: number) => (w < 90 ? ICONS : Math.min(400, Math.max(120, Math.round(w))))

  function grab(e: PointerEvent) {
    ;(e.currentTarget as HTMLElement).setPointerCapture(e.pointerId)
    dragged = s.tabsWidth
  }

  function pull(e: PointerEvent) {
    if (dragged === null) return
    const side = s.panel && !over.includes(s.panel) ? 264 : 0
    dragged = fit(s.tabsAt === 'left' ? e.clientX : innerWidth - e.clientX - side)
  }

  function drop() {
    if (dragged === null) return
    s.tabsWidth = dragged
    send('set', { key: 'tabs_width', value: String(dragged) })
    dragged = null
  }

  // Эти панели лежат поверх страницы и места не занимают.
  const over = ['tabs', 'search']

  const toggle = () => send('set', { key: 'tabs_width', value: String(s.tabsWidth > ICONS ? ICONS : 220) })

  // Панели могут сдвинуть место, не меняя его размера (вкладки слева и справа).
  $effect(() => {
    void [s.tabsAt, s.panel]
    report()
  })

  function go(e: SubmitEvent) {
    e.preventDefault()
    send('navigate', { text: typed ?? tab?.url ?? '' })
    typed = null
    input.blur()
  }

  function escape(e: KeyboardEvent) {
    if (e.key === 'Escape' && s.panel) send('panel')
  }

  function keydown(e: KeyboardEvent) {
    if (e.key === 'Escape') {
      typed = null
      input.blur()
      send('focusPage')
    }
  }

  const label = (t: Tab) => t.title || t.url || 'Новая вкладка'
</script>

<svelte:window onkeydown={escape} />

{#snippet windowButtons()}
  <!-- Пустое место тянет окно, двойной щелчок разворачивает. -->
  <div class="drag"></div>
  <div class="window">
    <button title="Свернуть" onclick={() => send('window', { action: 'min' })}>&#x2013;</button>
    <button title={s.maximized ? 'Восстановить' : 'Развернуть'} onclick={() => send('window', { action: 'max' })}>{s.maximized ? '❐' : '□'}</button>
    <button class="close" title="Закрыть" onclick={() => send('window', { action: 'close' })}>✕</button>
  </div>
{/snippet}

{#snippet tabStrip()}
<div class="tabs" class:column={s.tabsAt !== 'top'} class:icons style:width={s.tabsAt === 'top' ? null : `${width}px`}>
  {#each s.tabs as t (t.id)}
    <div class="tab" class:active={t.id === s.active} class:idle={t.state !== 'live'}>
      <button class="name" title={label(t)} onclick={() => send('activate', { id: t.id })} onauxclick={(e) => e.button === 1 && send('close', { id: t.id })}>
        {#if t.loading}<span class="dot">…</span>{:else if t.icon}<img src={t.icon} alt="" />{:else if icons}<b>{label(t)[0].toUpperCase()}</b>{/if}
        <span>{label(t)}</span>
      </button>
      <button class="x" title="Закрыть (Ctrl+W)" onclick={() => send('close', { id: t.id })}>×</button>
    </div>
  {/each}
  <button class="new" title="Новая вкладка (Ctrl+T)" onclick={() => send('new')}>+</button>
  {#if s.frame === 'tabs' && s.tabsAt === 'top'}{@render windowButtons()}{/if}
</div>
{/snippet}

{#snippet grip()}
  <!-- Край колонки: тянуть, двойной щелчок сворачивает в значки и обратно. -->
  <div class="grip" role="separator" title="Ширина вкладок" onpointerdown={grab} onpointermove={pull} onpointerup={drop} onlostpointercapture={drop} ondblclick={toggle}></div>
{/snippet}

{#if s.tabsAt === 'top'}{@render tabStrip()}{/if}

<div class="bar">
  <button title="Назад (Alt+←)" disabled={!s.back} onclick={() => send('back')}>←</button>
  <button title="Вперёд (Alt+→)" disabled={!s.forward} onclick={() => send('forward')}>→</button>
  {#if tab?.loading}
    <button title="Остановить" onclick={() => send('stop')}>✕</button>
  {:else}
    <button title="Обновить (F5)" onclick={() => send('reload')}>⟳</button>
  {/if}
  <form onsubmit={go}>
    <input
      bind:this={input}
      value={typed ?? tab?.url ?? ''}
      oninput={(e) => (typed = e.currentTarget.value)}
      onfocus={(e) => e.currentTarget.select()}
      onkeydown={keydown}
      placeholder="Адрес или поиск"
      spellcheck="false"
    />
  </form>
  <button class="star" title="В избранное (Ctrl+D)" onclick={() => send('bookmark')}>{s.bookmarked ? '★' : '☆'}</button>
  {#if s.tabsAt === 'hidden'}
    <button class="count" class:pressed={s.panel === 'tabs'} title="Вкладки (Ctrl+Shift+A)" onclick={() => send('panel', { kind: 'tabs' })}>▤ {s.tabs.length}</button>
  {/if}
  {#if s.notice}<span class="notice">{s.notice}</span>{/if}
  {#if s.offer}
    <span class="offer" title={`${s.offer.username || 'без имени'} на ${s.offer.site}`}>
      <span>{s.offer.update ? 'Обновить пароль' : 'Сохранить пароль'} {s.offer.username} на {s.offer.site}?</span>
      <button class="yes" onclick={() => send('offer', { answer: 'save' })}>Да</button>
      <button class="never" title="Больше не спрашивать на этом сайте" onclick={() => send('offer', { answer: 'never' })}>Никогда</button>
      <button class="later" title="Не сейчас" onclick={() => send('offer', { answer: 'later' })}>✕</button>
    </span>
  {/if}
  {#if s.zoom !== 100}
    <button title="Вернуть 100% (Ctrl+0)" onclick={() => send('zoomReset')}>{s.zoom}%</button>
  {/if}
  {#if s.keys > 0 || s.panel === 'passwords'}
    <button class="keys" class:pressed={s.panel === 'passwords'} title="Пароли для этого сайта (Ctrl+Shift+L заполняет)" onclick={() => send('panel', { kind: 'passwords' })}>🔑 {s.keys}</button>
  {/if}
  {#if s.protected !== null}
    <button class="shield" class:off={!s.protected} class:pressed={s.panel === 'blocker'} title="Блокировщик: уровень для сайта и журнал" onclick={() => send('panel', { kind: 'blocker' })}>
      🛡 {s.protected ? s.blocked : 'выкл'}
    </button>
  {/if}
  <button title="Поиск везде (Ctrl+K)" class="find" class:pressed={s.panel === 'search'} onclick={() => send('panel', { kind: 'search' })}>🔍</button>
  <button title="Избранное (Ctrl+Shift+O)" class="library" class:pressed={s.panel === 'bookmarks'} onclick={() => send('panel', { kind: 'bookmarks' })}>☰</button>
  {#if !s.off.includes('history')}<button title="История (Ctrl+H)" class="past" class:pressed={s.panel === 'history'} onclick={() => send('panel', { kind: 'history' })}>🕘</button>{/if}
  {#if !s.off.includes('downloads')}<button title="Загрузки (Ctrl+J)" class="loads" class:pressed={s.panel === 'downloads'} onclick={() => send('panel', { kind: 'downloads' })}>⭳</button>{/if}
  <button title="Настройки (Ctrl+,)" class:pressed={s.panel === 'settings'} onclick={() => send('panel', { kind: 'settings' })}>⚙</button>
  {#if s.frame === 'tabs' && s.tabsAt !== 'top'}{@render windowButtons()}{/if}
</div>

<div class="middle">
  {#if s.tabsAt === 'left'}{@render tabStrip()}{@render grip()}{/if}
  <div class="page" class:edge={s.tabsAt === 'hidden'} bind:this={hole}></div>
  {#if s.tabsAt === 'right'}{@render grip()}{@render tabStrip()}{/if}
  {#if s.panel && !over.includes(s.panel)}<div class="side"></div>{/if}
</div>

<style>
  :global(body) {
    display: flex;
    flex-direction: column;
  }
  .tabs {
    display: flex;
    flex: none;
    gap: 2px;
    padding: 4px 0 0 6px;
    height: 30px;
  }
  .tab,
  .new,
  .window {
    app-region: no-drag;
  }
  .tabs:not(.column) {
    app-region: drag;
  }
  .drag {
    flex: 1;
    min-width: 40px;
    align-self: stretch;
    app-region: drag;
  }
  .window {
    display: flex;
    flex: none;
    align-self: stretch;
  }
  .window button {
    width: 44px;
    height: auto;
    border-radius: 0;
  }
  .window .close:hover {
    background: #c42b1c;
    color: #fff;
  }
  .column .window,
  .column .drag {
    display: none;
  }
  .tab {
    display: flex;
    flex: 0 1 220px;
    min-width: 0;
    border-radius: var(--radius) var(--radius) 0 0;
  }
  .tab.active {
    background: var(--surface);
  }
  .tabs.column {
    flex-direction: column;
    box-sizing: border-box;
    height: auto;
    padding: 6px;
    overflow: hidden auto;
    scrollbar-width: thin;
  }
  .column .tab {
    flex: none;
    height: 30px;
    border-radius: var(--radius);
  }
  .column .new {
    width: auto;
    height: 30px;
  }
  .grip {
    flex: none;
    width: 4px;
    cursor: col-resize;
    touch-action: none;
    background: var(--surface);
  }
  .grip:hover,
  .grip:active {
    background: var(--border);
  }
  /* Только значки: название в подсказке, крестик в углу при наведении. */
  .icons .tab {
    position: relative;
  }
  .icons .name {
    justify-content: center;
    padding: 0;
  }
  .icons .name span:not(.dot) {
    display: none;
  }
  .icons .x {
    display: none;
    position: absolute;
    top: 0;
    right: 0;
    width: 14px;
    height: 14px;
    margin: 0;
    padding: 0;
    line-height: 12px;
    border-radius: 7px;
    background: var(--border);
  }
  .icons .tab:hover .x {
    display: block;
  }
  .icons .x:hover {
    background: #c42b1c;
    color: #fff;
  }
  .tab.idle .name {
    opacity: 0.6;
  }
  .name {
    display: flex;
    flex: 1;
    min-width: 0;
    align-items: center;
    gap: 6px;
    padding: 0 8px;
  }
  .name span:last-child {
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  img {
    width: 16px;
    height: 16px;
  }
  .x {
    width: 24px;
    margin: 3px;
  }
  .new {
    width: 30px;
    flex: none;
  }
  .bar {
    display: flex;
    flex: none;
    height: 38px;
    align-items: center;
    gap: 4px;
    padding: 0 0 0 6px;
    background: var(--surface);
  }
  .bar button {
    min-width: 30px;
    height: 30px;
  }
  form {
    flex: 1;
    display: flex;
  }
  form input {
    flex: 1;
    height: 26px;
    border: 1px solid var(--border);
    border-radius: 13px;
    padding: 0 12px;
    font: inherit;
    background: var(--field);
    color: inherit;
  }
  .notice {
    color: var(--warning);
    white-space: nowrap;
  }
  .offer {
    display: flex;
    flex: none;
    align-items: center;
    gap: 2px;
    padding-left: 8px;
    border: 1px solid var(--border);
    border-radius: var(--radius);
  }
  .offer > span {
    max-width: 360px;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .shield.off {
    color: var(--danger);
  }
  .middle {
    display: flex;
    flex: 1;
    min-height: 0;
  }
  .page {
    flex: 1;
    min-width: 0;
    background: var(--surface);
  }
  /* Скрытые вкладки: у края остаётся полоска, за которой следит окно. */
  .page.edge {
    margin-left: 3px;
  }
  /* Место под боковую панель: сама она — отдельный WebView поверх. */
  .side {
    width: 264px;
    flex: none;
  }
</style>
