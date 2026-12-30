<script lang="ts">
  // Быстрый доступ на пустой вкладке: плитки сайтов. Пока только сеткой.
  import { flip } from 'svelte/animate'
  import { host, send } from './host'

  type Tile = { url: string; title: string; icon: string }
  type Offer = { url: string; title: string; from: string }

  let { tiles, icons, incognito }: { tiles: Tile[]; icons: Record<string, string>; incognito: boolean } = $props()

  // Пока плитку несут, порядок здешний: пришедшее состояние его не сбивает.
  let order: string[] | null = $state(null)
  let shown = $derived(order ? (order.map((u) => tiles.find((t) => t.url === u)).filter(Boolean) as Tile[]) : tiles)

  let adding = $state(false)
  let offers: Offer[] = $state([])
  let address = $state('')
  let name = $state('')
  let renaming: { url: string; title: string } | null = $state(null)
  let doomed = $state('')

  let sources = $derived([...new Set(offers.map((o) => o.from))])
  const label = (t: { title: string; url: string }) => t.title || t.url
  const focus = (node: HTMLInputElement) => node.focus()

  $effect(() => {
    const listen = (e: MessageEvent) => e.data.suggest && (offers = e.data.suggest)
    host.addEventListener('message', listen)
    return () => host.removeEventListener('message', listen)
  })

  function start() {
    adding = !adding
    address = name = ''
    if (adding) send('dialSuggest')
  }

  function add(url: string, title: string) {
    send('dialAdd', { url, title })
    offers = offers.filter((o) => o.url !== url)
  }

  function submit(e: SubmitEvent) {
    e.preventDefault()
    if (!address.trim()) return
    add(address, name)
    address = name = ''
    adding = false
  }

  function rename(e: SubmitEvent) {
    e.preventDefault()
    if (renaming) send('dialRename', { url: renaming.url, title: renaming.title })
    renaming = null
  }

  function remove(url: string) {
    // Со второго нажатия: крестик легко задеть.
    if (doomed !== url) return void (doomed = url)
    doomed = ''
    send('dialRemove', { url })
  }

  // Перетаскивание: копия едет под мышью, остальные расступаются.
  let grabbed: { url: string; pointer: number; x: number; y: number; dx: number; dy: number } | null = null
  let carried: { url: string; x: number; y: number } | null = $state(null)
  let ghost = $derived(tiles.find((t) => t.url === carried?.url))
  let dragged = false
  let grid: HTMLDivElement

  function take(e: PointerEvent, url: string) {
    dragged = false
    if (e.button !== 0) return
    const box = (e.currentTarget as HTMLElement).parentElement!.getBoundingClientRect()
    grabbed = { url, pointer: e.pointerId, x: e.clientX, y: e.clientY, dx: e.clientX - box.left, dy: e.clientY - box.top }
  }

  function shift(e: PointerEvent) {
    const g = grabbed
    if (!g || e.pointerId !== g.pointer) return
    if (e.buttons === 0) return put()
    if (!carried) {
      if (Math.hypot(e.clientX - g.x, e.clientY - g.y) < 6) return
      order = tiles.map((t) => t.url)
      try {
        grid.setPointerCapture(g.pointer)
      } catch {}
    }
    dragged = true
    carried = { url: g.url, x: e.clientX - g.dx, y: e.clientY - g.dy }
    // Места считаем по разметке, а не по тому, что сейчас едет на экране.
    const box = grid.getBoundingClientRect()
    const x = e.clientX - box.left
    const y = e.clientY - box.top
    const over = [...grid.querySelectorAll<HTMLElement>('[data-dial]')].find((n) => x >= n.offsetLeft && x < n.offsetLeft + n.offsetWidth && y >= n.offsetTop && y < n.offsetTop + n.offsetHeight)?.dataset.dial
    if (!order || !over || over === g.url) return
    const list = order.filter((u) => u !== g.url)
    list.splice(order.indexOf(over), 0, g.url)
    order = list
  }

  async function put() {
    if (carried && order) send('dialMove', { url: carried.url, to: order.indexOf(carried.url) })
    grabbed = null
    carried = null
  }

  // Свой порядок держим, пока не придёт такой же из программы.
  $effect(() => {
    if (!carried && order && tiles.map((t) => t.url).join('\n') === order.join('\n')) order = null
  })

  function open(e: MouseEvent, url: string) {
    if (!dragged) send('dialOpen', { url, newTab: e.ctrlKey || e.button === 1 })
  }

  function keys(e: KeyboardEvent) {
    if (e.key === 'Escape') {
      adding = false
      renaming = null
      doomed = ''
    }
  }
</script>

<svelte:window onkeydown={keys} onpointermove={shift} onpointerup={put} onpointercancel={put} />

<div class="dial" data-layout="grid">
  {#if incognito}<p class="note">🕶 Приватная вкладка: история, пароли и сама вкладка не сохраняются.</p>{/if}
  <div class="tiles" bind:this={grid}>
    {#each shown as t (t.url)}
      <div class="tile" data-dial={t.url} class:carried={carried?.url === t.url} animate:flip={{ duration: 140 }}>
        {#if renaming?.url === t.url}
          <form class="rename" onsubmit={rename}>
            <input bind:value={renaming.title} aria-label="Название плитки" use:focus />
            <button>Готово</button>
          </form>
        {:else}
          <button class="open" title={`${label(t)}\n${t.url}\nПеретащите, чтобы переставить`} onpointerdown={(e) => take(e, t.url)} onclick={(e) => open(e, t.url)} onauxclick={(e) => e.button === 1 && open(e, t.url)}>
            <span class="face">{#if icons[t.icon]}<img src={icons[t.icon]} alt="" draggable="false" />{:else}{label(t)[0]?.toUpperCase()}{/if}</span>
            <span class="name">{label(t)}</span>
          </button>
          <button class="act edit" title="Переименовать" onclick={() => (renaming = { url: t.url, title: t.title })}>✎</button>
          <button class="act del" class:sure={doomed === t.url} title={doomed === t.url ? 'Нажмите ещё раз, чтобы убрать' : 'Убрать из быстрого доступа'} onclick={() => remove(t.url)} onpointerleave={() => (doomed = '')}>×</button>
        {/if}
      </div>
    {/each}
    <div class="tile">
      <button class="open add" id="dial-add" class:pressed={adding} title="Добавить сайт в быстрый доступ" onclick={start}>
        <span class="face">+</span>
        <span class="name">Добавить сайт</span>
      </button>
    </div>
  </div>

  {#if adding}
    <div class="adding">
      {#each sources as from (from)}
        <h3>{from}</h3>
        <div class="offers">
          {#each offers.filter((o) => o.from === from) as o (o.url)}
            <button class="offer-site" title={o.url} onclick={() => add(o.url, o.title)}>+ {label(o)}</button>
          {/each}
        </div>
      {/each}
      <h3>Или впишите адрес</h3>
      <form onsubmit={submit}>
        <input id="dial-url" placeholder="Адрес сайта, например youtube.com" spellcheck="false" bind:value={address} />
        <input id="dial-name" placeholder="Название (необязательно)" bind:value={name} />
        <button id="dial-save">Добавить</button>
        <button type="button" onclick={() => (adding = false)}>Закрыть</button>
      </form>
    </div>
  {/if}
</div>

{#if carried && ghost}
  <div class="tile-ghost" style:left={`${carried.x}px`} style:top={`${carried.y}px`}>
    <span class="face">{#if icons[ghost.icon]}<img src={icons[ghost.icon]} alt="" draggable="false" />{:else}{label(ghost)[0]?.toUpperCase()}{/if}</span>
    <span class="name">{label(ghost)}</span>
  </div>
{/if}

<style>
  .dial {
    position: absolute;
    inset: 0;
    overflow: auto;
    padding: 32px 24px;
    scrollbar-width: thin;
  }
  .note {
    text-align: center;
  }
  .tiles {
    position: relative;
    display: flex;
    flex-wrap: wrap;
    justify-content: center;
    gap: 12px;
    max-width: 744px;
    margin: 0 auto;
  }
  .tile {
    position: relative;
    width: 112px;
    height: 100px;
  }
  .tile.carried {
    visibility: hidden;
  }
  .open,
  .tile-ghost {
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 8px;
    box-sizing: border-box;
    width: 112px;
    height: 100px;
    padding: 6px;
    background: var(--field);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    touch-action: none;
  }
  .add {
    background: none;
    border-style: dashed;
  }
  .face {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 40px;
    height: 40px;
    border-radius: 50%;
    background: var(--hover);
    font-size: 20px;
  }
  .face img {
    width: 28px;
    height: 28px;
  }
  .name {
    max-width: 100%;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .act {
    position: absolute;
    top: 3px;
    width: 24px;
    height: 24px;
    opacity: 0;
  }
  .edit {
    left: 3px;
  }
  .del {
    right: 3px;
  }
  .tile:hover .act,
  .act:focus-visible {
    opacity: 1;
  }
  /* Без мыши (планшет) кнопки видны всегда. */
  @media (hover: none) {
    .act {
      opacity: 0.6;
    }
  }
  .act.sure {
    opacity: 1;
    background: #c42b1c;
    color: #fff;
  }
  .rename {
    display: flex;
    flex-direction: column;
    justify-content: center;
    gap: 6px;
    height: 100%;
  }
  .rename button,
  .adding form button,
  .offer-site {
    border: 1px solid var(--border);
    padding: 4px 10px;
  }
  input {
    box-sizing: border-box;
    min-width: 0;
    background: var(--field);
    border: 1px solid var(--border);
    border-radius: 6px;
    padding: 5px 8px;
    user-select: text;
  }
  .adding {
    max-width: 744px;
    margin: 20px auto 0;
  }
  h3 {
    margin: 12px 0 6px;
    font-size: 13px;
  }
  .offers {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .offer-site {
    max-width: 240px;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .adding form {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  #dial-url {
    flex: 2 1 260px;
  }
  #dial-name {
    flex: 1 1 160px;
  }
  .tile-ghost {
    position: fixed;
    z-index: 5;
    pointer-events: none;
    border-color: var(--text);
    box-shadow: 0 4px 16px #0008;
  }
  :global(body:has(.tile-ghost)),
  :global(body:has(.tile-ghost) *) {
    cursor: grabbing !important;
  }
</style>
