<script lang="ts">
  import { host, send } from './host'

  type List = { id: string; title: string; on: boolean; date: number | null }
  type State = {
    panel: 'settings' | 'blocker' | 'tabs'
    tabs: { id: number; title: string; url: string; icon: string }[]
    active: number
    theme: string
    tabsAt: string
    frame: string
    blocked: number
    level: string
    autoUpdate: boolean
    lists: List[]
    status: string
    building: boolean
    rules: string
    site: string | null
    siteRule: [string, string] | null
    paused: boolean
    log: [number, string, string, string, string][]
  }

  const themes = [['system', 'Как в системе'], ['light', 'Светлая'], ['dark', 'Тёмная']] as const
  const places = [['top', 'Сверху'], ['left', 'Слева'], ['right', 'Справа'], ['hidden', 'Скрытые']] as const
  const levels = [['off', 'Выключена'], ['basic', 'Базовая'], ['standard', 'Стандартная'], ['max', 'Максимальная']] as const

  let s: State | null = $state(null)
  // Пока человек набирает правила, приходящее состояние их не затирает.
  let typed: string | null = $state(null)
  let filter = $state('')
  let log = $derived((s?.log ?? []).filter((e) => !filter || `${e[1]} ${e[2]} ${e[4]}`.toLowerCase().includes(filter.toLowerCase())))

  // Список вкладок: поиск и выбор стрелками.
  let query = $state('')
  let picked = $state(0)
  const label = (t: { title: string; url: string }) => t.title || t.url || 'Новая вкладка'
  let found = $derived((s?.tabs ?? []).filter((t) => `${t.title} ${t.url}`.toLowerCase().includes(query.toLowerCase())))

  // Сначала дело, потом закрытие: вместе с панелью пропадает и всё, что она не успела отправить.
  function choose(id: number) {
    send('activate', { id })
    send('panel')
  }

  function open() {
    send('new')
    send('panel')
  }

  function search(e: KeyboardEvent) {
    const step = e.key === 'ArrowDown' ? 1 : e.key === 'ArrowUp' ? -1 : 0
    if (step && found.length) {
      e.preventDefault()
      picked = (picked + step + found.length) % found.length
    } else if (e.key === 'Enter' && found.length) {
      choose(found[Math.min(picked, found.length - 1)].id)
    }
  }

  const focus = (node: HTMLInputElement) => node.focus()

  host.addEventListener('message', (e: MessageEvent) => (s = e.data))
  send('ready')

  const set = (key: string, value: string) => send('set', { key, value })
  const time = (ms: number) => new Date(ms).toLocaleTimeString('ru')
  const day = (ms: number | null) => (ms ? new Date(ms).toLocaleDateString('ru') : 'из программы')

  function print() {
    send('print')
    send('panel')
  }

  function saveRules() {
    send('rules', { text: typed ?? s?.rules ?? '' })
    typed = null
  }
</script>

<svelte:window onkeydown={(e) => e.key === 'Escape' && send('panel')} />

<main class:left={s?.panel === 'tabs'}>
  {#if s?.panel === 'tabs'}
    <h2>Вкладки</h2>
    <input id="search" placeholder="Поиск по вкладкам" spellcheck="false" bind:value={query} oninput={() => (picked = 0)} onkeydown={search} use:focus />
    <ul>
      {#each found as t, i (t.id)}
        <li class="tab" class:active={t.id === s.active} class:picked={query !== '' && i === picked}>
          <button class="name" title={t.url} onclick={() => choose(t.id)} onauxclick={(e) => e.button === 1 && send('close', { id: t.id })}>
            {#if t.icon}<img src={t.icon} alt="" />{:else}<i></i>{/if}
            <span>{label(t)}</span>
          </button>
          <button class="x" title="Закрыть" onclick={() => send('close', { id: t.id })}>×</button>
        </li>
      {/each}
    </ul>
    <button class="wide" id="new-tab" onclick={open}>+ Новая вкладка</button>
  {:else if s?.panel === 'settings'}
    <h2>Настройки</h2>
    <fieldset>
      <legend>Тема</legend>
      {#each themes as [value, text] (value)}
        <label><input type="radio" name="theme" checked={s.theme === value} onchange={() => set('theme', value)} />{text}</label>
      {/each}
    </fieldset>
    <fieldset>
      <legend>Вкладки</legend>
      {#each places as [value, text] (value)}
        <label><input type="radio" name="tabs" checked={s.tabsAt === value} onchange={() => set('tabs', value)} />{text}</label>
      {/each}
    </fieldset>
    <label><input type="checkbox" id="frame" checked={s.frame === 'system'} onchange={(e) => set('frame', e.currentTarget.checked ? 'system' : 'tabs')} />Заголовок окна Windows</label>
    <fieldset>
      <legend>Блокировка на всех сайтах</legend>
      <select id="level" value={s.level} onchange={(e) => set('level', e.currentTarget.value)}>
        {#each levels as [value, text] (value)}<option {value}>{text}</option>{/each}
      </select>
    </fieldset>
    <fieldset>
      <legend>Списки фильтров</legend>
      {#each s.lists as l (l.id)}
        <label class="list">
          <input type="checkbox" name={l.id} checked={l.on} onchange={(e) => set(l.id, e.currentTarget.checked ? 'on' : 'off')} />
          <span>{l.title}<small>{day(l.date)}</small></span>
        </label>
      {/each}
      <label><input type="checkbox" checked={s.autoUpdate} onchange={(e) => set('auto_update', e.currentTarget.checked ? 'on' : 'off')} />Обновлять самим</label>
      <button class="wide" disabled={s.building} onclick={() => send('update')}>Обновить сейчас</button>
      {#if s.status}<p>{s.status}</p>{/if}
    </fieldset>
    <fieldset>
      <legend>Свои правила</legend>
      <textarea rows="5" spellcheck="false" placeholder={'||реклама.пример^\n@@||разрешить.пример^'} value={typed ?? s.rules} oninput={(e) => (typed = e.currentTarget.value)}></textarea>
      <button class="wide" id="save-rules" onclick={saveRules}>Сохранить</button>
    </fieldset>
    <button class="wide" title="Ctrl+P" onclick={print}>⎙ Печать…</button>
  {:else if s?.panel === 'blocker'}
    <h2>Блокировщик</h2>
    {#if s.site}
      <p><b>{s.siteRule ? s.siteRule[0] : s.site}</b> и поддомены</p>
      <select id="site-level" value={s.siteRule?.[1] ?? ''} onchange={(e) => send('siteLevel', { level: e.currentTarget.value })}>
        <option value="">Как в настройках</option>
        {#each levels as [value, text] (value)}<option {value}>{text}</option>{/each}
      </select>
      <label><input type="checkbox" id="pause" checked={s.paused} onchange={(e) => send('pause', { on: e.currentTarget.checked })} />Пауза до перезапуска</label>
      <p>Заблокировано на странице: {s.blocked}</p>
    {:else}
      <p>Откройте сайт, чтобы настроить защиту для него.</p>
    {/if}
    <h3>Журнал</h3>
    <input id="filter" placeholder="Поиск в журнале" bind:value={filter} spellcheck="false" />
    <ul>
      {#each log as [at, site, domain, kind, list], i (i)}
        <li title={`${list}\nна ${site}, ${kind}`}>
          <span>{domain}<small>{time(at)} · {list.split(':')[0]}</small></span>
          <button title="Всегда разрешать этот домен" onclick={() => send('allow', { domain })}>✓</button>
        </li>
      {/each}
    </ul>
    <button class="wide" onclick={() => send('clearLog')}>Очистить журнал</button>
  {/if}
</main>

<style>
  main {
    box-sizing: border-box;
    height: 100vh;
    padding: 0 12px 12px;
    overflow-y: auto;
    scrollbar-width: thin;
    background: var(--surface);
    border-left: 1px solid var(--border);
  }
  main.left {
    border-left: 0;
    border-right: 1px solid var(--border);
  }
  #search {
    box-sizing: border-box;
    width: 100%;
    background: var(--field);
    border: 1px solid var(--border);
    border-radius: 6px;
    padding: 4px 6px;
    user-select: text;
  }
  .tab {
    border-bottom: 0;
    border-radius: 6px;
  }
  .tab.active,
  .tab.picked {
    background: var(--field);
  }
  .tab.picked {
    outline: 1px solid var(--border);
  }
  .name {
    display: flex;
    flex: 1;
    min-width: 0;
    align-items: center;
    gap: 6px;
    height: 30px;
    padding: 0 6px;
    text-align: left;
  }
  .tab .name span {
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .name img,
  .name i {
    width: 16px;
    height: 16px;
    flex: none;
  }
  h2 {
    font-size: 15px;
  }
  h3 {
    font-size: 13px;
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
  small {
    display: block;
    opacity: 0.6;
  }
  select,
  textarea,
  #filter {
    box-sizing: border-box;
    width: 100%;
    background: var(--field);
    border: 1px solid var(--border);
    border-radius: 6px;
    padding: 4px 6px;
  }
  textarea {
    resize: vertical;
    user-select: text;
  }
  .wide {
    width: 100%;
    height: 30px;
    margin-top: 4px;
    border: 1px solid var(--border);
  }
  ul {
    margin: 6px 0;
    padding: 0;
    list-style: none;
  }
  li {
    display: flex;
    align-items: center;
    gap: 4px;
    padding: 2px 0;
    border-bottom: 1px solid var(--border);
  }
  li span {
    flex: 1;
    min-width: 0;
    overflow-wrap: anywhere;
  }
  li button {
    width: 24px;
    height: 24px;
  }
</style>
