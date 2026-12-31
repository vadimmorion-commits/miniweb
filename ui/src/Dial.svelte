<script lang="ts">
  // Быстрый доступ на пустой вкладке: плитки сайтов сеткой, по кругу или листами.
  import { swipe } from './swipe'
  import { flip } from 'svelte/animate'
  import { host, send } from './host'
  import Choice from './Choice.svelte'
  import Icon from './Icon.svelte'
  import { look } from './look.svelte'

  type Tile = { url: string; title: string; icon: string }
  type Offer = { url: string; title: string; from: string }

  let { tiles, icons, incognito, layout: chosen }: { tiles: Tile[]; icons: Record<string, string>; incognito: boolean; layout: string } = $props()

  const ALL = [['grid', 'Сетка'], ['circle', 'По кругу'], ['pages', 'Листами']] as const
  // В узком окне кругу тесно: вместо него сетка, и выбрать его нельзя.
  let layouts = $derived(look.narrow ? ALL.filter(([k]) => k !== 'circle') : ALL)
  let layout = $derived(look.narrow && chosen === 'circle' ? 'grid' : chosen)
  const PER_PAGE = 6
  const ON_RING = 10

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

  // Листы: на каждом шесть мест, «+ Добавить сайт» занимает место после последней плитки.
  let asked = $state(0)
  let pages = $derived(Math.ceil((tiles.length + 1) / PER_PAGE))
  let page = $derived(Math.min(asked, pages - 1))
  // Кольцо: сверху стоит плитка `spin`, дальше по часовой стрелке; больше десяти сразу не показываем.
  let spin = $state(0)
  let pointed = $state('')
  let top = $derived(shown.length ? ((spin % shown.length) + shown.length) % shown.length : 0)
  let ring = $derived(Math.min(shown.length, ON_RING))
  let centre = $derived(shown.find((t) => t.url === pointed) ?? shown[top])
  // Что рисуем и каким по счёту на кольце.
  let drawn = $derived(
    layout === 'pages'
      ? shown.slice(page * PER_PAGE, (page + 1) * PER_PAGE).map((t) => ({ t, at: 0 }))
      : layout === 'circle'
        ? shown.map((t, i) => ({ t, at: (i - top + shown.length) % shown.length })).filter((p) => p.at < ring)
        : shown.map((t) => ({ t, at: 0 })),
  )
  const spot = (at: number) => {
    const angle = (at / ring) * Math.PI * 2 - Math.PI / 2
    return `translate(${Math.round(Math.cos(angle) * 160)}px, ${Math.round(Math.sin(angle) * 160)}px)`
  }

  function step(by: number) {
    pointed = ''
    if (layout === 'pages') asked = (page + by + pages) % pages
    else spin = top + by
  }

  function wheel(e: WheelEvent) {
    if (layout !== 'grid' && e.deltaY && !adding && (layout === 'circle' || pages > 1)) step(e.deltaY > 0 ? 1 : -1)
  }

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
    // По кругу переставлять некуда смотреть: порядок меняют в сетке и листами.
    // Палец в листах листает, а не переставляет.
    if (e.button !== 0 || layout === 'circle' || (layout === 'pages' && e.pointerType === 'touch')) return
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
    // Над номером листа: открываем его и кладём плитку в начало.
    const sheet = (document.elementFromPoint(e.clientX, e.clientY) as HTMLElement | null)?.closest<HTMLElement>('[data-page]')
    if (sheet && order) {
      const to = +sheet.dataset.page!
      if (to !== page) {
        asked = to
        const list = order.filter((u) => u !== g.url)
        list.splice(to * PER_PAGE, 0, g.url)
        order = list
      }
      return
    }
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
    if (layout !== 'grid' && (e.key === 'ArrowLeft' || e.key === 'ArrowRight') && !(e.target as HTMLElement).closest('input, textarea')) {
      step(e.key === 'ArrowRight' ? 1 : -1)
    }
    if (e.key === 'Escape') {
      adding = false
      renaming = null
      doomed = ''
    }
  }
</script>

<svelte:window onkeydown={keys} onpointermove={shift} onpointerup={put} onpointercancel={put} />

{#snippet tile(t: Tile)}
  {#if renaming?.url === t.url}
    <form class="rename" onsubmit={rename}>
      <input bind:value={renaming.title} aria-label="Название плитки" use:focus />
      <button>Готово</button>
    </form>
  {:else}
    <button class="open sheen" title={`${label(t)}\n${t.url}${layout === 'circle' ? '' : '\nПеретащите, чтобы переставить'}`} onpointerdown={(e) => take(e, t.url)} onclick={(e) => open(e, t.url)} onauxclick={(e) => e.button === 1 && open(e, t.url)}>
      <span class="face">{#if icons[t.icon]}<img src={icons[t.icon]} alt="" draggable="false" />{:else}{label(t)[0]?.toUpperCase()}{/if}</span>
      <span class="name">{label(t)}</span>
    </button>
    <button class="act edit" title="Переименовать" onclick={() => (renaming = { url: t.url, title: t.title })}><Icon name="edit" size={14} /></button>
    <button class="act del" class:sure={doomed === t.url} title={doomed === t.url ? 'Нажмите ещё раз, чтобы убрать' : 'Убрать из быстрого доступа'} onclick={() => remove(t.url)} onpointerleave={() => (doomed = '')}><Icon name="close" size={12} /></button>
  {/if}
{/snippet}

{#snippet plus()}
  <button class="open add" id="dial-add" class:pressed={adding} title="Добавить сайт в быстрый доступ" onclick={start}>
    <span class="face"><Icon name="plus" size={20} /></span>
    <span class="name">Добавить сайт</span>
  </button>
{/snippet}

<div class="dial" data-layout={layout} onwheel={wheel} use:swipe={(by) => layout !== 'grid' && (layout === 'circle' || pages > 1) && step(by)}>
  <div class="layouts"><Choice id="dial-layout" label="Как разложить плитки" options={layouts} value={layout} pick={(value) => send('set', { key: 'dial_layout', value })} /></div>
  {#if incognito}<p class="note"><Icon name="incognito" /> Приватная вкладка: история, пароли и сама вкладка не сохраняются.</p>{/if}
  <div class="stage">
    {#if layout === 'pages'}<button class="arrow" id="dial-prev" title="Предыдущий лист (←)" disabled={pages < 2} data-page={(page + pages - 1) % pages} onclick={() => step(-1)}><Icon name="left" size={18} /></button>{/if}
    <div class="tiles" class:odd={page % 2 === 1} bind:this={grid}>
      {#each drawn as { t, at } (t.url)}
        <div class="tile" data-dial={t.url} class:carried={carried?.url === t.url} class:top={layout === 'circle' && at === 0} style:transform={layout === 'circle' ? spot(at) : null} animate:flip={{ duration: layout === 'circle' ? 0 : 140 }} onpointerenter={() => (pointed = t.url)}>
          {@render tile(t)}
        </div>
      {/each}
      {#if layout === 'circle'}
        <div class="hub">
          {#if centre}
            <small>{shown.indexOf(centre) + 1} из {shown.length}</small>
            <b>{label(centre)}</b>
            <small>{centre.url.replace(/^https?:\/\//, '')}</small>
            <button id="dial-go" onclick={() => send('dialOpen', { url: centre.url, newTab: false })}>Открыть</button>
          {/if}
          <button id="dial-add" class:pressed={adding} title="Добавить сайт в быстрый доступ" onclick={start}><Icon name="plus" size={14} /> Добавить сайт</button>
        </div>
      {:else if layout !== 'pages' || page === pages - 1}
        <div class="tile">{@render plus()}</div>
      {/if}
    </div>
    {#if layout === 'pages'}<button class="arrow" id="dial-next" title="Следующий лист (→)" disabled={pages < 2} data-page={(page + 1) % pages} onclick={() => step(1)}><Icon name="right" size={18} /></button>{/if}
  </div>
  {#if layout === 'pages'}
    <div class="pager">
      {#each { length: pages } as _, i}
        <button data-page={i} aria-pressed={i === page} onclick={() => (asked = i)}>Лист {i + 1}</button>
      {/each}
    </div>
  {:else if layout === 'circle' && shown.length > 1}
    <div class="pager">
      <button id="dial-back" onclick={() => step(-1)}><Icon name="left" size={14} /> Повернуть</button>
      <button id="dial-forward" onclick={() => step(1)}>Дальше <Icon name="right" size={14} /></button>
    </div>
  {/if}

  {#if adding}
    <div class="adding">
      {#each sources as from (from)}
        <h3>{from}</h3>
        <div class="offers">
          {#each offers.filter((o) => o.from === from) as o (o.url)}
            <button class="offer-site" title={o.url} onclick={() => add(o.url, o.title)}><Icon name="plus" size={14} /> {label(o)}</button>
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
    padding: 12px 24px;
    scrollbar-width: thin;
  }
  .layouts {
    display: flex;
    justify-content: center;
    margin-bottom: 12px;
  }
  .stage {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 12px;
  }
  .stage > .tiles {
    flex: 1;
  }
  .arrow {
    flex: none;
    width: 40px;
    height: 40px;
    border: 1px solid var(--border);
    border-radius: 50%;
    font-size: 20px;
  }
  .pager {
    display: flex;
    flex-wrap: wrap;
    justify-content: center;
    gap: 6px;
    margin-top: 10px;
  }
  .pager button {
    height: 30px;
    padding: 0 12px;
    border: 1px solid var(--border);
  }
  .pager button[aria-pressed='true'] {
    background: var(--text);
    color: var(--surface);
  }
  /* Лист всегда одной высоты и ширины: стрелки и номера не прыгают. */
  [data-layout='pages'] .stage > .tiles {
    flex: 0 1 392px;
    align-content: flex-start;
    height: 212px;
    padding: 12px;
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--surface);
    box-shadow: 4px 4px 0 -1px var(--surface), 4px 4px 0 0 var(--border);
  }
  [data-layout='circle'] .stage > .tiles {
    flex: none;
    width: 420px;
    max-width: none;
    height: 396px;
  }
  [data-layout='circle'] .tile {
    position: absolute;
    top: 160px;
    left: 166px;
    width: 88px;
    height: 76px;
  }
  [data-layout='circle'] .open {
    width: 88px;
    height: 76px;
    gap: 4px;
  }
  [data-layout='circle'] .tile.top .open {
    border-color: var(--text);
  }
  [data-layout='circle'] .rename input {
    width: 88px;
  }
  .hub {
    position: absolute;
    top: 114px;
    left: 126px;
    box-sizing: border-box;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 4px;
    width: 168px;
    height: 168px;
    padding: 12px;
    border: 1px dashed var(--border);
    border-radius: 50%;
    text-align: center;
  }
  .hub b,
  .hub small {
    max-width: 100%;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .hub small {
    opacity: 0.65;
  }
  .hub button {
    padding: 2px 10px;
    border: 1px solid var(--border);
    white-space: nowrap;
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
    position: relative;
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
