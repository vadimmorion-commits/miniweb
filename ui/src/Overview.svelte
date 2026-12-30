<script lang="ts">
  import { send } from './host'
  import Groups from './Groups.svelte'
  import GroupName from './GroupName.svelte'

  type Tab = { id: number; title: string; url: string; icon: string; private: boolean; split?: boolean }
  let { tabs, active, groups, group, icons }: { tabs: Tab[]; active: number; groups: [number, string][]; group: number; icons: Record<string, string> } = $props()

  const label = (t: Tab) => t.title || t.url || 'Новая вкладка'
  let query = $state('')
  // −1: отмечена та вкладка, что открыта.
  let picked = $state(-1)
  let found = $derived(tabs.filter((t) => `${t.title} ${t.url}`.toLowerCase().includes(query.trim().toLowerCase())))
  let at = $derived(Math.max(0, Math.min(picked < 0 ? found.findIndex((t) => t.id === active) : picked, found.length - 1)))
  let list: HTMLUListElement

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
    const cards = [...list.children] as HTMLElement[]
    return Math.max(1, cards.filter((c) => c.offsetTop === cards[0].offsetTop).length)
  }

  function key(e: KeyboardEvent) {
    if (e.key === 'Enter') {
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
    list.children[at]?.scrollIntoView({ block: 'nearest' })
  })

  const focus = (node: HTMLInputElement) => node.focus()
</script>

<header>
  <input id="overview-search" placeholder="Поиск по названию и адресу" spellcheck="false" bind:value={query} oninput={() => (picked = query ? 0 : -1)} onkeydown={key} use:focus />
  <Groups {groups} current={group} />
  <GroupName {groups} />
  <button id="overview-new" title="Новая вкладка (Ctrl+T)" onclick={() => open('new')}>+ Вкладка</button>
  <button id="overview-private" title="Приватная вкладка (Ctrl+Shift+N)" onclick={() => open('newPrivate')}>🕶 Приватная</button>
  <button id="overview-close" title="Закрыть обзор (Esc)" onclick={() => send('panel')}>✕ Закрыть</button>
</header>
<ul bind:this={list}>
  {#each found as t, i (t.id)}
    <li class:active={t.id === active} class:picked={i === at} class:private={t.private} oncontextmenu={(e) => (e.preventDefault(), send('tabMenu', { id: t.id }))}>
      <button class="card" title={t.url} onclick={() => choose(t.id)} onauxclick={(e) => e.button === 1 && send('close', { id: t.id })}>
        <span class="head">
          {#if t.private}<i>🕶</i>{:else if icons[t.icon]}<img src={icons[t.icon]} alt="" draggable="false" />{:else}<i class="letter">{label(t)[0].toUpperCase()}</i>{/if}
          <b>{t.split ? '◫ ' : ''}{label(t)}</b>
        </span>
        <small>{t.url || 'пустая'}</small>
      </button>
      <button class="x" title="Закрыть вкладку" onclick={() => send('close', { id: t.id })}>×</button>
    </li>
  {/each}
</ul>
{#if !found.length}<p>Ничего не нашлось.</p>{/if}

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
