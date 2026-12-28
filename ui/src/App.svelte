<script lang="ts">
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
    tabsAt: 'top' | 'left' | 'right'
    theme: 'system' | 'light' | 'dark'
    settingsOpen: boolean
  }

  // Команды уходят в Rust, оттуда приходит всё состояние целиком.
  const host = (window as any).chrome.webview
  const send = (cmd: string, args: object = {}) => host.postMessage({ cmd, ...args })

  let s: State = $state({ tabs: [], active: 0, back: false, forward: false, zoom: 100, blocked: 0, protected: null, notice: '', tabsAt: 'top', theme: 'system', settingsOpen: false })

  const themes = [['system', 'Как в системе'], ['light', 'Светлая'], ['dark', 'Тёмная']] as const
  const places = [['top', 'Сверху'], ['left', 'Слева'], ['right', 'Справа']] as const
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
  // Панели могут сдвинуть место, не меняя его размера (вкладки слева и справа).
  $effect(() => {
    void [s.tabsAt, s.settingsOpen]
    report()
  })

  function go(e: SubmitEvent) {
    e.preventDefault()
    send('navigate', { text: typed ?? tab?.url ?? '' })
    typed = null
    input.blur()
  }

  function escape(e: KeyboardEvent) {
    if (e.key === 'Escape' && s.settingsOpen) send('settings')
  }

  function print() {
    send('settings')
    send('print')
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

{#snippet tabStrip()}
<div class="tabs" class:column={s.tabsAt !== 'top'}>
  {#each s.tabs as t (t.id)}
    <div class="tab" class:active={t.id === s.active} class:idle={t.state !== 'live'}>
      <button class="name" title={label(t)} onclick={() => send('activate', { id: t.id })} onauxclick={(e) => e.button === 1 && send('close', { id: t.id })}>
        {#if t.loading}<span class="dot">…</span>{:else if t.icon}<img src={t.icon} alt="" />{/if}
        <span>{label(t)}</span>
      </button>
      <button class="x" title="Закрыть (Ctrl+W)" onclick={() => send('close', { id: t.id })}>×</button>
    </div>
  {/each}
  <button class="new" title="Новая вкладка (Ctrl+T)" onclick={() => send('new')}>+</button>
</div>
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
  {#if s.notice}<span class="notice">{s.notice}</span>{/if}
  {#if s.zoom !== 100}
    <button title="Вернуть 100% (Ctrl+0)" onclick={() => send('zoomReset')}>{s.zoom}%</button>
  {/if}
  {#if s.protected !== null}
    <button class="shield" class:off={!s.protected} title={s.protected ? 'Блокировка включена. Нажмите, чтобы выключить на этом сайте' : 'Блокировка выключена на этом сайте'} onclick={() => send('toggleBlocker')}>
      🛡 {s.protected ? s.blocked : 'выкл'}
    </button>
  {/if}
  <button title="Загрузки (Ctrl+J)" onclick={() => send('downloads')}>⭳</button>
  <button title="Настройки (Ctrl+,)" class:pressed={s.settingsOpen} onclick={() => send('settings')}>⚙</button>
</div>

<div class="middle">
  {#if s.tabsAt === 'left'}{@render tabStrip()}{/if}
  <div class="page" bind:this={hole}></div>
  {#if s.tabsAt === 'right'}{@render tabStrip()}{/if}
  {#if s.settingsOpen}
    <aside>
      <h2>Настройки</h2>
      <fieldset>
        <legend>Тема</legend>
        {#each themes as [value, text] (value)}
          <label><input type="radio" name="theme" checked={s.theme === value} onchange={() => send('set', { key: 'theme', value })} />{text}</label>
        {/each}
      </fieldset>
      <fieldset>
        <legend>Вкладки</legend>
        {#each places as [value, text] (value)}
          <label><input type="radio" name="tabs" checked={s.tabsAt === value} onchange={() => send('set', { key: 'tabs', value })} />{text}</label>
        {/each}
      </fieldset>
      <button class="wide" title="Ctrl+P" onclick={print}>⎙ Печать…</button>
    </aside>
  {/if}
</div>

<style>
  /* Токены темы: всё оформление берёт цвета только отсюда. */
  :global(:root) {
    color-scheme: light dark;
    --frame: #dfe1e5;
    --surface: #f6f7f9;
    --field: #ffffff;
    --border: #c9ccd1;
    --text: #1c1c1e;
    --hover: #0000001a;
    --warning: #8a4b00;
    --danger: #a00000;
    --radius: 8px;
  }
  @media (prefers-color-scheme: dark) {
    :global(:root) {
      --frame: #1e1f22;
      --surface: #2b2d31;
      --field: #1e1f22;
      --border: #4a4d53;
      --text: #e6e6e8;
      --hover: #ffffff1f;
      --warning: #ffb454;
      --danger: #ff7b72;
    }
  }
  :global(body) {
    margin: 0;
    height: 100vh;
    overflow: hidden;
    display: flex;
    flex-direction: column;
    font: 13px 'Segoe UI', sans-serif;
    background: var(--frame);
    color: var(--text);
    user-select: none;
  }
  button {
    border: 0;
    background: none;
    color: inherit;
    font: inherit;
    border-radius: 6px;
    cursor: default;
  }
  button:not(:disabled):hover,
  button.pressed {
    background: var(--hover);
  }
  button:disabled {
    opacity: 0.35;
  }
  .tabs {
    display: flex;
    flex: none;
    gap: 2px;
    padding: 4px 6px 0;
    height: 30px;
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
    width: 220px;
    height: auto;
    padding: 6px;
    overflow-y: auto;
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
    padding: 0 6px;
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
  aside {
    width: 240px;
    padding: 0 12px;
    overflow-y: auto;
    background: var(--surface);
    border-left: 1px solid var(--border);
  }
  h2 {
    font-size: 15px;
  }
  fieldset {
    margin: 0 0 12px;
    border: 1px solid var(--border);
    border-radius: var(--radius);
  }
  label {
    display: flex;
    gap: 6px;
    padding: 3px 0;
  }
  .wide {
    width: 100%;
    height: 32px;
    border: 1px solid var(--border);
  }
</style>
