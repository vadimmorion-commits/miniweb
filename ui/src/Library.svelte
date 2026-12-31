<script lang="ts">
  import { onMount } from 'svelte'
  import Icon from './Icon.svelte'
  import { host, send } from './host'

  let { panel }: { panel: 'search' | 'bookmarks' | 'history' | 'downloads' } = $props()

  type Found = { kind: 'tab' | 'bookmark' | 'history' | 'command'; title: string; url: string; id: number }
  type Mark = { id: number; url: string; title: string; folder: string; tags: string }
  type Visit = { url: string; title: string; time: number }
  type Load = { id: number; name: string | null; from: string | null; time: number; size: number; total: number; state: string; exists: boolean; open: boolean }

  let results: Found[] = $state([])
  let marks: Mark[] = $state([])
  let visits: Visit[] = $state([])
  let loads: Load[] = $state([])
  let status = $state('')
  let query = $state('')
  let picked = $state(0)
  let edited: (Mark & { fresh: string }) | null = $state(null)
  let folderNames: string[] = $state([])
  // Метки: выбранная оставляет только отмеченные ею ссылки.
  let tag = $state('')
  const split = (tags: string) => tags.split(',').map((t) => t.trim()).filter(Boolean)
  const has = (tags: string, one: string) => split(tags).some((t) => t.toLowerCase() === one.toLowerCase())
  let tagNames = $derived([...new Map(marks.flatMap((m) => split(m.tags)).map((t) => [t.toLowerCase(), t])).values()].sort((a, b) => a.localeCompare(b, 'ru')))
  function toggle(one: string) {
    if (!edited) return
    edited.tags = (has(edited.tags, one) ? split(edited.tags).filter((t) => t.toLowerCase() !== one.toLowerCase()) : [...split(edited.tags), one]).join(', ')
  }
  let newFolder = $state('')
  // Вопрос перед любым удалением.
  let confirm: { text: string; run: () => void } | null = $state(null)
  let asked = 0

  // Разбор по папкам и похожие ссылки: сначала показ, потом действие.
  type Proposed = { id: number; to: string; why: string }
  let proposal: Proposed[] | null = $state(null)
  let unchecked: number[] = $state([])
  let everything = $state(false)
  let similar: number[][] | null = $state(null)
  let canUnsort = $state(false)
  let chosen = $derived((proposal ?? []).filter((p) => !unchecked.includes(p.id)).map((p) => p.id))
  let targets = $derived([...new Set((proposal ?? []).map((p) => p.to))].sort())
  let groups = $derived((similar ?? []).map((g) => marks.filter((m) => g.includes(m.id))).filter((g) => g.length > 1))
  const mark = (id: number) => marks.find((m) => m.id === id)

  function propose() {
    similar = null
    unchecked = []
    send('libPropose', { all: everything })
  }

  function sort() {
    send('libSort', { ids: chosen, all: everything })
    proposal = null
  }

  // Перетаскивание ссылки в папку мышью.
  let drag: { id: number; title: string; x: number; y: number; over: string | null; moved: boolean } | null = $state(null)
  let dragged = false

  function grab(e: PointerEvent, m: Mark) {
    dragged = false
    if (e.button !== 0) return
    drag = { id: m.id, title: m.title || m.url, x: e.clientX, y: e.clientY, over: null, moved: false }
  }

  function pull(e: PointerEvent) {
    if (!drag) return
    // Дрожание при щелчке перетаскиванием не считается.
    if (!drag.moved && Math.hypot(e.clientX - drag.x, e.clientY - drag.y) < 6) return
    drag.moved = true
    drag.x = e.clientX
    drag.y = e.clientY
    const under = document.elementFromPoint(e.clientX, e.clientY)
    drag.over = under?.closest<HTMLElement>('[data-folder]')?.dataset.folder ?? null
    if (e.clientY < 40) under?.closest('[data-folder]')?.scrollIntoView({ block: 'center' })
    else if (e.clientY > innerHeight - 40) under?.closest('[data-folder]')?.scrollIntoView({ block: 'center' })
  }

  function drop() {
    if (drag?.moved) {
      dragged = true
      const from = marks.find((m) => m.id === drag!.id)?.folder
      if (drag.over !== null && drag.over !== from) send('libMove', { id: drag.id, folder: drag.over })
    }
    drag = null
  }

  const kinds = { tab: 'вкладка', bookmark: 'избранное', history: 'история', command: 'команда' }
  const focus = (node: HTMLInputElement) => node.focus()
  const when = (s: number) => new Date(s * 1000).toLocaleString('ru', { day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit' })
  const bytes = (n: number) => (n < 1024 * 1024 ? `${Math.round(n / 1024)} КБ` : `${(n / 1024 / 1024).toFixed(1)} МБ`)

  // Последняя строка поиска всегда ведёт в интернет или по набранному адресу.
  let rows: Found[] = $derived(query.trim() ? [...results, { kind: 'history', title: `Открыть или искать: ${query}`, url: query, id: -1 }] : results)

  // Метка, которую сняли с последней ссылки, перестаёт и отбирать.
  let only = $derived(tagNames.includes(tag) ? tag : '')
  let shown = $derived(marks.filter((m) => (!only || has(m.tags, only)) && (!query || `${m.title} ${m.url} ${m.folder} ${m.tags}`.toLowerCase().includes(query.toLowerCase()))))
  // Пустые папки видны, пока ничего не ищем.
  let folders = $derived([...new Set([...(query || only ? [] : ['', ...folderNames]), ...shown.map((m) => m.folder)])].sort())

  function ask() {
    picked = 0
    if (panel === 'search') send('libSearch', { text: query, n: ++asked })
    else if (panel === 'history') send('libList', { text: query })
  }

  onMount(() => {
    const listen = (e: MessageEvent) => {
      const m = e.data
      // Ответ на уже изменённый запрос не показываем.
      if (m.reply === 'results' && m.n === asked) results = m.items
      else if (m.reply === 'bookmarks') {
        marks = m.items
        folderNames = m.folders
        status = m.status ?? ''
        canUnsort = m.unsort
        const found = marks.find((x) => x.id === m.edit)
        if (found) edited = { ...found, fresh: '' }
      }
      else if (m.reply === 'proposal') proposal = m.moves
      else if (m.reply === 'similar') similar = m.groups
      else if (m.reply === 'history') visits = m.items
      // Пришла история с другого компьютера.
      else if (m.reply === 'historyChanged') send('libList', { text: query })
      else if (m.reply === 'downloads') loads = m.items
    }
    host.addEventListener('message', listen)
    if (panel === 'search') ask()
    else send('libList', { text: '' })
    return () => host.removeEventListener('message', listen)
  })

  const pick = (item: { kind: string; url: string; id?: number }, newTab = false) => send('libPick', { ...item, newTab })

  function keys(e: KeyboardEvent) {
    const step = e.key === 'ArrowDown' ? 1 : e.key === 'ArrowUp' ? -1 : 0
    if (step && rows.length) {
      e.preventDefault()
      picked = (picked + step + rows.length) % rows.length
      requestAnimationFrame(() => document.querySelector('.picked')?.scrollIntoView({ block: 'nearest' }))
    } else if (e.key === 'Enter' && rows.length) {
      pick(rows[Math.min(picked, rows.length - 1)], e.ctrlKey)
    }
  }

  async function load(e: Event & { currentTarget: HTMLInputElement }) {
    const input = e.currentTarget
    const file = input.files?.[0]
    if (file) send('libImport', { text: file.size <= 10 * 1024 * 1024 ? await file.text() : '' })
    input.value = ''
  }

  function save(e: SubmitEvent) {
    e.preventDefault()
    if (edited) send('libEdit', { id: edited.id, title: edited.title, folder: edited.fresh.trim() || edited.folder, tags: edited.tags })
    edited = null
  }

  function create(e: SubmitEvent) {
    e.preventDefault()
    if (newFolder.trim()) send('libFolderNew', { folder: newFolder })
    newFolder = ''
  }

  const day = (s: number) => {
    const d = new Date(s * 1000).toDateString()
    if (d === new Date().toDateString()) return 'Сегодня'
    if (d === new Date(Date.now() - 86_400_000).toDateString()) return 'Вчера'
    return new Date(s * 1000).toLocaleDateString('ru', { day: 'numeric', month: 'long', year: 'numeric' })
  }
  const time = (s: number) => new Date(s * 1000).toLocaleTimeString('ru', { hour: '2-digit', minute: '2-digit' })
  const clearing = [['day', 'за сутки'], ['week', 'за неделю'], ['all', 'всю']] as const
</script>

{#if panel === 'search'}
  <input class="query" id="find" placeholder="Вкладки, избранное, история, команды" spellcheck="false" bind:value={query} oninput={ask} onkeydown={keys} use:focus />
  <ul>
    {#each rows as r, i (i)}
      <li class:picked={i === picked}>
        <button class="row" title={r.url} onclick={(e) => pick(r, e.ctrlKey)}>
          <span>{r.title || r.url}{#if r.url && r.id !== -1}<small>{r.url}</small>{/if}</span>
          {#if r.id !== -1}<em>{kinds[r.kind]}</em>{/if}
        </button>
      </li>
    {/each}
  </ul>
{:else if panel === 'bookmarks'}
  <h2>Избранное</h2>
  {@render asking()}
  {#if edited}
    <form class="editor" onsubmit={save}>
      <label>Название<input class="query" id="mark-title" bind:value={edited.title} use:focus /></label>
      <label>Папка
        <select class="query" id="mark-select" bind:value={edited.folder}>
          <option value="">Без папки</option>
          {#each folderNames as f (f)}<option value={f}>{f}</option>{/each}
        </select>
      </label>
      <label>или новая папка<input class="query" id="mark-folder" placeholder="Например, Работа/Отчёты" bind:value={edited.fresh} /></label>
      <label>Метки через запятую<input class="query" id="mark-tags" placeholder="Например, срочно, почитать" bind:value={edited.tags} /></label>
      {#if tagNames.length}
        <div class="tags">
          {#each tagNames as t (t)}<button type="button" class:on={has(edited.tags, t)} aria-pressed={has(edited.tags, t)} onclick={() => toggle(t)}>{t}</button>{/each}
        </div>
      {/if}
      <button class="wide" id="mark-save">Сохранить</button>
      <button class="wide" type="button" id="mark-remove" onclick={() => { const m = edited!; confirm = { text: `Удалить «${m.title || m.url}» из избранного?`, run: () => (send('libDelete', { id: m.id }), (edited = null)) } }}>Удалить из избранного</button>
      <button class="wide" type="button" onclick={() => (edited = null)}>Закрыть</button>
    </form>
  {/if}
  <input class="query" id="marks" placeholder="Поиск в избранном" spellcheck="false" bind:value={query} />
  <form class="new" onsubmit={create}>
    <input class="query" id="folder-name" placeholder="Новая папка" spellcheck="false" bind:value={newFolder} />
    <button class="act" id="folder-add" title="Создать папку"><Icon name="plus" /></button>
  </form>
  {#if status}<p id="lib-status">{status}</p>{/if}
  {#if canUnsort}<button class="wide" id="unsort" onclick={() => send('libUnsort')}>Вернуть, как было до разбора</button>{/if}
  {#if marks.length > 1}
    <button class="wide" id="sort-open" onclick={propose}>Разобрать по папкам…</button>
    <button class="wide" id="similar-open" onclick={() => ((proposal = null), send('libSimilar'))}>Найти похожие ссылки…</button>
  {/if}
  {#if proposal}
    <div class="editor">
      <label><input type="checkbox" id="sort-all" bind:checked={everything} onchange={propose} /> и те, что уже в папках</label>
      {#if !proposal.length}<p id="sort-none">Перекладывать нечего: для этих ссылок правила не нашли папку.</p>{/if}
      {#each targets as to (to)}
        <div class="target"><Icon name="forward" size={14} /> {to}</div>
        {#each proposal.filter((p) => p.to === to) as p (p.id)}
          <label class="move">
            <input type="checkbox" checked={!unchecked.includes(p.id)} onchange={() => (unchecked = unchecked.includes(p.id) ? unchecked.filter((i) => i !== p.id) : [...unchecked, p.id])} />
            <span>{mark(p.id)?.title || mark(p.id)?.url}<small>{p.why}{mark(p.id)?.folder ? ` · сейчас: ${mark(p.id)?.folder}` : ''}</small></span>
          </label>
        {/each}
      {/each}
      {#if chosen.length}<button class="wide" id="sort-run" onclick={sort}>Переложить: {chosen.length}</button>{/if}
      <button class="wide" id="sort-close" onclick={() => (proposal = null)}>Закрыть</button>
    </div>
  {/if}
  {#if similar}
    <div class="editor">
      {#if !groups.length}<p id="similar-none">Похожих ссылок нет.</p>{/if}
      {#each groups as group (group[0].id)}
        <ul class="group">
          {#each group as m (m.id)}
            <li>
              <span title={m.url}>{m.title || m.url}<small>{m.folder || 'Без папки'} · {m.url}</small></span>
              <button class="act del" title="Удалить" onclick={() => (confirm = { text: `Удалить «${m.title || m.url}» (${m.url}) из избранного?`, run: () => send('libDelete', { id: m.id }) })}><Icon name="close" size={12} /></button>
            </li>
          {/each}
        </ul>
      {/each}
      <button class="wide" id="similar-close" onclick={() => (similar = null)}>Закрыть</button>
    </div>
  {/if}
  {#if tagNames.length}
    <div class="tags" id="tag-filter" title="Показать только отмеченные этой меткой">
      {#each tagNames as t (t)}<button class:on={only === t} aria-pressed={only === t} onclick={() => (tag = only === t ? '' : t)}>{t}</button>{/each}
    </div>
  {/if}
  {#if !marks.length}<p>Пока пусто. Звёздочка в адресной строке или Ctrl+D добавляет страницу.</p>{/if}
  {#each folders as folder (folder)}
    {@const inside = shown.filter((m) => m.folder === folder)}
    <details open={!folder || !!query || !!only} data-folder={folder} class:over={drag?.moved && drag.over === folder}>
      <summary>{folder || 'Без папки'} <small>({inside.length})</small></summary>
      {#if folder}<button class="wide here" onclick={() => send('libHere', { folder })}><Icon name="plus" size={14} /> открытую страницу сюда</button>{/if}
      {#if folder && !inside.length && !query}<button class="wide drop" onclick={() => (confirm = { text: `Удалить пустую папку «${folder}»?`, run: () => send('libFolderDelete', { folder }) })}>Удалить папку</button>{/if}
      <ul>
        {#each inside as m (m.id)}
          <li class="mark">
            <button class="row" title={m.url} onpointerdown={(e) => grab(e, m)} onclick={(e) => dragged || pick({ kind: 'bookmark', url: m.url }, e.ctrlKey)}><span>{m.title || m.url}{#if m.tags}<small>{m.tags}</small>{/if}</span></button>
            <button class="act edit" title="Название, папка и метки" onclick={() => (edited = { ...m, fresh: '' })}><Icon name="edit" size={14} /></button>
            <button class="act del" title="Удалить" onclick={() => (confirm = { text: `Удалить «${m.title || m.url}» из избранного?`, run: () => send('libDelete', { id: m.id }) })}><Icon name="close" size={12} /></button>
          </li>
        {/each}
      </ul>
    </details>
  {/each}
  {#if drag?.moved}<div class="ghost" style="left: {drag.x + 8}px; top: {drag.y + 8}px">{drag.title}</div>{/if}
  {#if marks.length}<button class="wide" id="mark-export" onclick={() => send('libExport')}>Выгрузить в HTML-файл</button>{/if}
  <label class="file">Загрузить HTML из Chrome, Edge или Firefox<input type="file" id="mark-file" accept=".html,.htm" onchange={load} /></label>
{:else if panel === 'history'}
  <h2>История</h2>
  {@render asking()}
  <input class="query" id="past" placeholder="Найти по названию или адресу" spellcheck="false" bind:value={query} oninput={ask} use:focus />
  {#if visits.length}
    <details>
      <summary id="clear-open">Очистить историю…</summary>
      {#each clearing as [period, text] (period)}
        <button class="wide" id="clear-{period}" onclick={() => (confirm = { text: `Удалить ${period === 'all' ? 'всю историю' : `историю ${text}`}? Вернуть будет нельзя.`, run: () => send('libClear', { period }) })}>Удалить {text}</button>
      {/each}
    </details>
  {:else}
    <p>{query ? 'Ничего не найдено.' : 'История пуста. Здесь появятся открытые страницы.'}</p>
  {/if}
  <ul>
    {#each visits as v, i (v.url)}
      {#if !query && (!i || day(v.time) !== day(visits[i - 1].time))}<li class="day">{day(v.time)}</li>{/if}
      <li class="visit">
        <button class="row" title={v.url} onclick={(e) => pick({ kind: 'history', url: v.url }, e.ctrlKey)}><span>{v.title || v.url}<small>{query ? when(v.time) : time(v.time)} · {v.url.split('/')[2]}</small></span></button>
        <button class="act del" title="Убрать из истории" onclick={() => (confirm = { text: `Убрать из истории «${v.title || v.url}»?`, run: () => send('libForget', { url: v.url, text: query }) })}><Icon name="close" size={12} /></button>
      </li>
    {/each}
  </ul>
  {#if visits.length === 500}<p>Показаны последние 500, остальное найдёт поиск.</p>{/if}
{:else}
  <h2>Загрузки</h2>
  {@render asking()}
  {#if !loads.length}<p>Пока ничего не скачано.</p>{/if}
  <ul>
    {#each loads as d (d.id)}
      <li class="load">
        <span>{d.name}<small>{d.from} · {when(d.time)}</small>
          <small>{#if d.state === 'running'}{bytes(d.size)}{d.total > 0 ? ` из ${bytes(d.total)}` : ''}{:else if d.state === 'failed'}не скачано{:else if !d.exists}файла уже нет{:else}{bytes(d.size)}{/if}</small></span>
        {#if d.state === 'running'}<button class="act cancel" title="Отменить" onclick={() => send('libCancel', { id: d.id })}><Icon name="stop" size={14} /></button>{/if}
        {#if d.open && d.exists}<button class="act" title="Открыть" onclick={() => send('libOpen', { id: d.id })}><Icon name="external" size={14} /></button>{/if}
        {#if d.state === 'done' && d.exists}<button class="act" title="Показать в папке" onclick={() => send('libFolder', { id: d.id })}><Icon name="folder" size={14} /></button>{/if}
      </li>
    {/each}
  </ul>
  {#if loads.length}<button class="wide" id="wipe" onclick={() => (confirm = { text: 'Очистить список загрузок? Сами файлы останутся.', run: () => send('libWipe') })}>Очистить список</button>{/if}
{/if}

<svelte:window onpointermove={pull} onpointerup={drop} onpointercancel={() => (drag = null)} />

{#snippet asking()}
  {#if confirm}
    <div class="confirm">
      <p>{confirm.text}</p>
      <button class="wide sure" id="yes" onclick={() => { confirm!.run(); confirm = null }}>Удалить</button>
      <button class="wide" id="no" onclick={() => (confirm = null)}>Отмена</button>
    </div>
  {/if}
{/snippet}

<style>
  h2 {
    font-size: 15px;
  }
  .query {
    box-sizing: border-box;
    width: 100%;
    margin-top: 4px;
    background: var(--field);
    border: 1px solid var(--border);
    border-radius: 6px;
    padding: 5px 8px;
    user-select: text;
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
    border-radius: 6px;
  }
  li.picked {
    background: var(--field);
    outline: 1px solid var(--border);
  }
  li > span,
  .row span {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .row {
    display: flex;
    flex: 1;
    min-width: 0;
    align-items: center;
    gap: 6px;
    height: auto;
    padding: 3px 6px;
    text-align: left;
  }
  small,
  em {
    display: block;
    overflow: hidden;
    text-overflow: ellipsis;
    opacity: 0.6;
    font-size: 11px;
    font-style: normal;
  }
  .act {
    width: 24px;
    height: 24px;
    flex: none;
  }
  form {
    flex: 1;
  }
  .sure {
    background: #c42b1c;
    color: #fff;
  }
  /* Вопрос виден, даже если список прокручен. */
  .confirm {
    position: sticky;
    top: 0;
    padding-bottom: 6px;
    background: var(--surface);
    border-bottom: 1px solid var(--border);
  }
  .editor {
    padding-bottom: 8px;
    margin-bottom: 8px;
    border-bottom: 1px solid var(--border);
  }
  .editor label {
    display: block;
    padding: 3px 0;
  }
  .new {
    display: flex;
    align-items: center;
    gap: 4px;
  }
  .tags {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
    margin: 6px 0;
  }
  .tags button {
    border: 1px solid var(--border);
    border-radius: 10px;
    padding: 1px 9px;
  }
  .tags .on {
    background: var(--text);
    border-color: var(--text);
    color: var(--surface);
  }
  .new .act {
    margin-top: 4px;
    border: 1px solid var(--border);
  }
  details.over {
    outline: 2px dashed var(--border);
    background: var(--field);
  }
  .ghost {
    position: fixed;
    max-width: 200px;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
    padding: 3px 8px;
    border: 1px solid var(--border);
    border-radius: 6px;
    background: var(--surface);
    pointer-events: none;
  }
  .target {
    padding: 6px 0 2px;
    font-weight: 600;
  }
  .move {
    display: flex;
    gap: 6px;
  }
  .editor .move {
    display: flex;
  }
  .move span {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .group {
    padding-bottom: 4px;
    border-bottom: 1px solid var(--border);
  }
  .day {
    padding: 8px 6px 2px;
    font-weight: 600;
  }
  summary small {
    display: inline;
  }
  summary {
    cursor: pointer;
    font-weight: 600;
    padding: 3px 0;
  }
  .wide {
    width: 100%;
    height: 30px;
    margin-top: 4px;
    border: 1px solid var(--border);
  }
  .file {
    display: flex;
    justify-content: center;
    box-sizing: border-box;
    margin-top: 8px;
    padding: 6px 8px;
    border: 1px solid var(--border);
    border-radius: var(--radius);
    text-align: center;
    cursor: pointer;
  }
  .file input {
    position: absolute;
    width: 1px;
    height: 1px;
    opacity: 0;
  }
</style>
