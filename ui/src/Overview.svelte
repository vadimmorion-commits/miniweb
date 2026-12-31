<script lang="ts">
  import { swipe } from './swipe'
  import { send } from './host'
  import Groups from './Groups.svelte'
  import GroupName from './GroupName.svelte'
  import Choice from './Choice.svelte'
  import Icon from './Icon.svelte'
  import { look } from './look.svelte'

  type Tab = { id: number; title: string; url: string; icon: string; private: boolean; split?: boolean; pinned?: boolean }
  let { tabs, active, groups, group, icons, layout: chosen }: { tabs: Tab[]; active: number; groups: [number, string][]; group: number; icons: Record<string, string>; layout: string } = $props()
  // В узком окне карусели тесно: вместо неё сетка.
  let layout = $derived(look.narrow && chosen === 'carousel' ? 'grid' : chosen)

  const ALL = [['grid', 'Сетка'], ['carousel', 'Карусель'], ['sheets', 'Листы']] as const
  let layouts = $derived(look.narrow ? ALL.filter(([k]) => k !== 'carousel') : ALL)
  const PER_SHEET = 4

  const label = (t: Tab) => t.title || t.url || 'Новая вкладка'
  let query = $state('')
  // −1: отмечена та вкладка, что открыта.
  let picked = $state(-1)
  let found = $derived(tabs.filter((t) => `${t.title} ${t.url}`.toLowerCase().includes(query.trim().toLowerCase())))
  let at = $derived(Math.max(0, Math.min(picked < 0 ? found.findIndex((t) => t.id === active) : picked, found.length - 1)))
  let list: HTMLUListElement
  // Листы и карусель следуют за отмеченной вкладкой: отдельного «номера листа» нет.
  let sheets = $derived(Math.max(1, Math.ceil(found.length / PER_SHEET)))
  let sheet = $derived(Math.floor(at / PER_SHEET))
  // Что рисуем: в карусели — среднюю и по две с боков, в листах — один лист.
  let drawn = $derived(
    found
      .map((t, i) => ({ t, i }))
      .filter(({ i }) => (layout === 'carousel' ? Math.abs(i - at) <= 2 : layout !== 'sheets' || Math.floor(i / PER_SHEET) === sheet)),
  )
  const go = (i: number) => (picked = Math.max(0, Math.min(i, found.length - 1)))

  function wheel(e: WheelEvent) {
    if (!e.deltaY || layout === 'grid') return
    e.preventDefault()
    go(at + Math.sign(e.deltaY) * (layout === 'sheets' ? PER_SHEET : 1))
  }

  function choose(id: number) {
    send('activate', { id })
    // Последней: вместе с обзором пропадает всё, что он не успел отправить.
    send('panel')
  }

  function open(cmd: string) {
    send(cmd)
    send('panel')
  }

  // Сколько плиток в строке: столько стоят на одной высоте с первой.
  const columns = () => {
    if (layout === 'carousel') return 1
    const cards = [...list.children] as HTMLElement[]
    return Math.max(1, cards.filter((c) => c.offsetTop === cards[0].offsetTop).length)
  }

  function key(e: KeyboardEvent) {
    if (e.key === 'PageDown' || e.key === 'PageUp') {
      e.preventDefault()
      return void go(at + (e.key === 'PageDown' ? PER_SHEET : -PER_SHEET))
    }
    if (e.key === 'Enter') {
      // На кнопке Enter нажимает её саму.
      if ((e.target as HTMLElement).closest('button')) return
      if (found.length) choose(found[at].id)
      return
    }
    // Влево и вправо ходят по плиткам, пока в поле нечего править.
    const step = e.key === 'ArrowDown' ? columns() : e.key === 'ArrowUp' ? -columns() : query ? 0 : e.key === 'ArrowRight' ? 1 : e.key === 'ArrowLeft' ? -1 : 0
    if (!step) return
    e.preventDefault()
    if (at + step >= 0 && at + step < found.length) picked = at + step
  }

  $effect(() => {
    void [at, found.length]
    if (layout === 'grid') list.children[at]?.scrollIntoView({ block: 'nearest' })
  })

  const focus = (node: HTMLInputElement) => node.focus()
</script>

<svelte:window onkeydown={key} />

<header>
  <input id="overview-search" placeholder="Поиск по названию и адресу" spellcheck="false" bind:value={query} oninput={() => (picked = query ? 0 : -1)} use:focus />
  <Choice id="overview-layout" label="Вид обзора" options={layouts} value={layout} pick={(value) => send('set', { key: 'overview_layout', value })} />
  <Groups {groups} current={group} />
  <GroupName {groups} />
  <button id="overview-new" title="Новая вкладка (Ctrl+T)" onclick={() => open('new')}><Icon name="plus" size={14} /> Вкладка</button>
  <button id="overview-private" title="Приватная вкладка (Ctrl+Shift+N)" onclick={() => open('newPrivate')}><Icon name="incognito" size={14} /> Приватная</button>
  <button id="overview-close" title="Закрыть обзор (Esc)" onclick={() => send('panel')}><Icon name="close" size={14} /> Закрыть</button>
</header>
<div class="view" data-layout={layout} onwheel={wheel} use:swipe={(by) => layout !== 'grid' && go(at + by * (layout === 'sheets' ? PER_SHEET : 1))}>
{#if layout === 'sheets'}<button class="arrow" id="sheet-prev" title="Предыдущий лист (PageUp)" disabled={!sheet} onclick={() => go((sheet - 1) * PER_SHEET)}><Icon name="left" size={18} /></button>{/if}
<ul bind:this={list} class:odd={sheet % 2 === 1}>
  {#each drawn as { t, i } (t.id)}
    <li class="sheen" data-offset={layout === 'carousel' ? i - at : null} style:--o={layout === 'carousel' ? i - at : null} class:active={t.id === active} class:picked={i === at} class:private={t.private} oncontextmenu={(e) => (e.preventDefault(), send('tabMenu', { id: t.id }))}>
      <button class="card" title={t.url} onclick={() => (layout === 'carousel' && i !== at ? go(i) : choose(t.id))} onauxclick={(e) => e.button === 1 && send('close', { id: t.id })}>
        <span class="head">
          {#if t.private}<i><Icon name="incognito" /></i>{:else if icons[t.icon]}<img src={icons[t.icon]} alt="" draggable="false" />{:else}<i class="letter">{label(t)[0].toUpperCase()}</i>{/if}
          <b>{#if t.split}<Icon name="split" size={14} /> {/if}{label(t)}</b>
        </span>
        <small>{t.pinned ? 'закреплена · ' : ''}{t.url || 'пустая'}</small>
      </button>
      {#if !t.pinned}<button class="x" title="Закрыть вкладку" onclick={() => send('close', { id: t.id })}><Icon name="close" size={14} /></button>{/if}
    </li>
  {/each}
</ul>
{#if layout === 'sheets'}<button class="arrow" id="sheet-next" title="Следующий лист (PageDown)" disabled={sheet >= sheets - 1} onclick={() => go((sheet + 1) * PER_SHEET)}><Icon name="right" size={18} /></button>{/if}
</div>
{#if !found.length}
  <p class="hint">Ничего не нашлось.</p>
{:else if layout === 'carousel'}
  <div class="pager">
    <button id="carousel-prev" disabled={!at} onclick={() => go(at - 1)}><Icon name="left" size={14} /> Назад</button>
    <span id="carousel-at">{at + 1} / {found.length}</span>
    <button id="carousel-next" disabled={at >= found.length - 1} onclick={() => go(at + 1)}>Вперёд <Icon name="right" size={14} /></button>
  </div>
  <p class="hint">Стрелки и колесо мыши листают, Enter открывает среднюю вкладку. Щелчок по боковой ставит её в середину.</p>
{:else if layout === 'sheets'}
  <div class="pager">
    {#each { length: sheets } as _, n}
      <button data-sheet={n} aria-pressed={n === sheet} onclick={() => go(n * PER_SHEET)}>Лист {n + 1}</button>
    {/each}
  </div>
{/if}

<style>
  header {
    position: sticky;
    top: 0;
    z-index: 1;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
    padding: 12px 0;
    background: var(--surface);
  }
  input {
    flex: 1;
    min-width: 200px;
    height: 34px;
    box-sizing: border-box;
    padding: 0 12px;
    background: var(--field);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    user-select: text;
  }
  header > button {
    height: 34px;
    padding: 0 12px;
    border: 1px solid var(--border);
  }
  .view {
    display: flex;
    align-items: center;
    gap: 14px;
  }
  .view > ul {
    flex: 1;
    min-width: 0;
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
    align-items: center;
    justify-content: center;
    gap: 6px;
    margin-top: 18px;
  }
  .pager button {
    height: 32px;
    padding: 0 12px;
    border: 1px solid var(--border);
  }
  .pager button[aria-pressed='true'] {
    background: var(--text);
    color: var(--surface);
  }
  .hint {
    text-align: center;
    opacity: 0.7;
  }
  /* Листы: два на два, стопка позади; высота не меняется на последнем листе. */
  [data-layout='sheets'] {
    justify-content: center;
    margin-top: 24px;
  }
  [data-layout='sheets'] > ul {
    flex: 0 1 760px;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    grid-auto-rows: 80px;
    align-content: start;
    height: 202px;
    padding: 16px;
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--surface);
    box-shadow:
      6px 6px 0 -1px var(--surface),
      6px 6px 0 0 var(--border);
  }
  /* Карусель: средняя крупнее и впереди, соседние меньше и бледнее. */
  [data-layout='carousel'] > ul {
    display: block;
    position: relative;
    height: 220px;
    margin-top: 24px;
    overflow: hidden;
  }
  [data-layout='carousel'] li {
    position: absolute;
    top: 24px;
    left: calc(50% - 170px);
    width: 340px;
    transform: translateX(calc(var(--o) * 250px)) scale(0.85);
    opacity: 0.75;
    z-index: 2;
  }
  [data-layout='carousel'] li[data-offset='0'] {
    transform: scale(1.04);
    opacity: 1;
    z-index: 3;
  }
  [data-layout='carousel'] li[data-offset='-2'],
  [data-layout='carousel'] li[data-offset='2'] {
    transform: translateX(calc(var(--o) * 230px)) scale(0.7);
    opacity: 0.35;
    z-index: 1;
  }
  [data-layout='carousel'] .card {
    justify-content: space-between;
    height: 164px;
    padding: 20px 36px 20px 20px;
    font-size: 15px;
  }
  li:hover {
    border-color: var(--text);
  }
  ul {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(220px, 1fr));
    gap: 10px;
    margin: 0;
    padding: 2px;
    list-style: none;
  }
  li {
    position: relative;
    min-width: 0;
    background: var(--field);
    border: 1px solid var(--border);
    border-radius: var(--radius);
  }
  li.active {
    border-color: var(--text);
  }
  li.picked {
    outline: 2px solid var(--text);
  }
  li.private {
    border-top: 3px solid #7a4fc0;
  }
  .card {
    display: flex;
    flex-direction: column;
    gap: 8px;
    width: 100%;
    height: 78px;
    padding: 12px 36px 12px 12px;
    text-align: left;
  }
  .head {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
  }
  img,
  i {
    width: 20px;
    height: 20px;
    flex: none;
    font-style: normal;
  }
  .letter {
    line-height: 20px;
    text-align: center;
    border-radius: 4px;
    background: var(--hover);
  }
  b,
  small {
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  b {
    font-weight: 600;
  }
  small {
    display: block;
    max-width: 100%;
    opacity: 0.7;
  }
  .x {
    position: absolute;
    top: 4px;
    right: 4px;
    width: 28px;
    height: 28px;
  }
  .x:hover {
    background: #c42b1c;
    color: #fff;
  }
</style>
