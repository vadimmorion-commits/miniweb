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
  }

  // Команды уходят в Rust, оттуда приходит всё состояние целиком.
  const host = (window as any).chrome.webview
  const send = (cmd: string, args: object = {}) => host.postMessage({ cmd, ...args })

  let s: State = $state({ tabs: [], active: 0, back: false, forward: false, zoom: 100, blocked: 0, protected: null, notice: '' })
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

  function go(e: SubmitEvent) {
    e.preventDefault()
    send('navigate', { text: typed ?? tab?.url ?? '' })
    typed = null
    input.blur()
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

<div class="tabs">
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
  <button title="Печать (Ctrl+P)" onclick={() => send('print')}>⎙</button>
</div>

<style>
  :global(body) {
    margin: 0;
    height: 100vh;
    overflow: hidden;
    display: flex;
    flex-direction: column;
    font: 13px 'Segoe UI', sans-serif;
    background: #dfe1e5;
    color: #1c1c1e;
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
  button:not(:disabled):hover {
    background: #0000001a;
  }
  button:disabled {
    opacity: 0.35;
  }
  .tabs {
    display: flex;
    gap: 2px;
    padding: 4px 6px 0;
    height: 30px;
  }
  .tab {
    display: flex;
    flex: 0 1 220px;
    min-width: 0;
    border-radius: 8px 8px 0 0;
  }
  .tab.active {
    background: #f6f7f9;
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
    flex: 1;
    align-items: center;
    gap: 4px;
    padding: 0 6px;
    background: #f6f7f9;
  }
  .bar button {
    min-width: 30px;
    height: 30px;
  }
  form {
    flex: 1;
    display: flex;
  }
  input {
    flex: 1;
    height: 26px;
    border: 1px solid #c9ccd1;
    border-radius: 13px;
    padding: 0 12px;
    font: inherit;
    background: #fff;
    color: inherit;
  }
  .notice {
    color: #8a4b00;
    white-space: nowrap;
  }
  .shield.off {
    color: #a00;
  }
</style>
