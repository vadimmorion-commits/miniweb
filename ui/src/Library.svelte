<script lang="ts">
  import { onMount } from 'svelte'
  import { host, send } from './host'

  let { panel }: { panel: 'search' | 'bookmarks' | 'history' | 'downloads' } = $props()

  type Found = { kind: 'tab' | 'bookmark' | 'history' | 'command'; title: string; url: string; id: number }
  type Mark = { id: number; url: string; title: string; folder: string }
  type Visit = { url: string; title: string; time: number }
  type Load = { id: number; name: string | null; from: string | null; time: number; size: number; total: number; state: string; exists: boolean; open: boolean }

  let results: Found[] = $state([])
  let marks: Mark[] = $state([])
  let visits: Visit[] = $state([])
  let loads: Load[] = $state([])
  let status = $state('')
  let query = $state('')
  let picked = $state(0)
  let edited: Mark | null = $state(null)
  let doomed = $state('')
  let asked = 0

  const kinds = { tab: 'вкладка', bookmark: 'избранное', history: 'история', command: 'команда' }
  const focus = (node: HTMLInputElement) => node.focus()
  const when = (s: number) => new Date(s * 1000).toLocaleString('ru', { day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit' })
  const bytes = (n: number) => (n < 1024 * 1024 ? `${Math.round(n / 1024)} КБ` : `${(n / 1024 / 1024).toFixed(1)} МБ`)

  // Последняя строка поиска всегда ведёт в интернет или по набранному адресу.
  let rows: Found[] = $derived(query.trim() ? [...results, { kind: 'history', title: `Открыть или искать: ${query}`, url: query, id: -1 }] : results)

  let shown = $derived(marks.filter((m) => !query || `${m.title} ${m.url} ${m.folder}`.toLowerCase().includes(query.toLowerCase())))
  let folders = $derived([...new Set(shown.map((m) => m.folder))])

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
      else if (m.reply === 'bookmarks') ((marks = m.items), (status = m.status ?? status))
      else if (m.reply === 'history') visits = m.items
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
    if (edited) send('libEdit', { ...edited })
    edited = null
  }

  // Удаление и очистка — со второго нажатия.
  function sure(key: string, run: () => void) {
    if (doomed !== key) return void (doomed = key)
    doomed = ''
    run()
  }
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
  <input class="query" id="marks" placeholder="Поиск в избранном" spellcheck="false" bind:value={query} use:focus />
  {#if status}<p id="lib-status">{status}</p>{/if}
  {#if !marks.length}<p>Пусто. Звёздочка в адресной строке или Ctrl+D добавляет страницу.</p>{/if}
  {#each folders as folder (folder)}
    <details open={!folder || !!query}>
      <summary>{folder || 'Без папки'}</summary>
      <ul>
        {#each shown.filter((m) => m.folder === folder) as m (m.id)}
          <li class="mark">
            {#if edited?.id === m.id}
              <form onsubmit={save}>
                <input class="query" id="mark-title" placeholder="Название" bind:value={edited.title} use:focus />
                <input class="query" id="mark-folder" placeholder="Папка, например Работа/Отчёты" bind:value={edited.folder} />
                <button class="wide" id="mark-save">Сохранить</button>
              </form>
            {:else}
              <button class="row" title={m.url} onclick={(e) => pick({ kind: 'bookmark', url: m.url }, e.ctrlKey)}><span>{m.title || m.url}</span></button>
              <button class="act edit" title="Изменить" onclick={() => (edited = { ...m })}>✎</button>
              <button class="act del" class:sure={doomed === `m${m.id}`} title="Удалить (два нажатия)" onclick={() => sure(`m${m.id}`, () => send('libDelete', { id: m.id }))}>×</button>
            {/if}
          </li>
        {/each}
      </ul>
    </details>
  {/each}
  <label class="file">Загрузить HTML из Chrome, Edge или Firefox<input type="file" id="mark-file" accept=".html,.htm" onchange={load} /></label>
{:else if panel === 'history'}
  <h2>История</h2>
  <input class="query" id="past" placeholder="Поиск в истории" spellcheck="false" bind:value={query} oninput={ask} use:focus />
  <ul>
    {#each visits as v (v.url)}
      <li class="visit">
        <button class="row" title={v.url} onclick={(e) => pick({ kind: 'history', url: v.url }, e.ctrlKey)}><span>{v.title || v.url}<small>{when(v.time)} · {v.url.split('/')[2]}</small></span></button>
        <button class="act del" title="Убрать из истории" onclick={() => send('libForget', { url: v.url, text: query })}>×</button>
      </li>
    {/each}
  </ul>
  <p>Стереть историю (два нажатия):</p>
  {#each [['hour', 'за час'], ['day', 'за сутки'], ['week', 'за неделю'], ['all', 'всю']] as [period, text] (period)}
    <button class="wide" id="clear-{period}" class:sure={doomed === period} onclick={() => sure(period, () => send('libClear', { period }))}>{text}</button>
  {/each}
{:else}
  <h2>Загрузки</h2>
  {#if !loads.length}<p>Пока ничего не скачано.</p>{/if}
  <ul>
    {#each loads as d (d.id)}
      <li class="load">
        <span>{d.name}<small>{d.from} · {when(d.time)}</small>
          <small>{#if d.state === 'running'}{bytes(d.size)}{d.total > 0 ? ` из ${bytes(d.total)}` : ''}{:else if d.state === 'failed'}не скачано{:else if !d.exists}файла уже нет{:else}{bytes(d.size)}{/if}</small></span>
        {#if d.state === 'running'}<button class="act cancel" title="Отменить" onclick={() => send('libCancel', { id: d.id })}>■</button>{/if}
        {#if d.open && d.exists}<button class="act" title="Открыть" onclick={() => send('libOpen', { id: d.id })}>↗</button>{/if}
        {#if d.state === 'done' && d.exists}<button class="act" title="Показать в папке" onclick={() => send('libFolder', { id: d.id })}>📂</button>{/if}
      </li>
    {/each}
  </ul>
  {#if loads.length}<button class="wide" id="wipe" title="Файлы останутся" onclick={() => send('libWipe')}>Очистить список</button>{/if}
{/if}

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
