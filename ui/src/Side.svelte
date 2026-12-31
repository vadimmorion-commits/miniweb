<script lang="ts">
  import { host, send } from './host'
  import Library from './Library.svelte'
  import Groups from './Groups.svelte'
  import GroupName from './GroupName.svelte'
  import Overview from './Overview.svelte'
  import Help from './Help.svelte'
  import Choice from './Choice.svelte'
  import Sound from './Sound.svelte'
  import Icon from './Icon.svelte'
  import { look } from './look.svelte'

  type List = { id: string; title: string; on: boolean; date: number | null }
  type Login = { id: number; origin: string; username: string; locked: boolean; here: boolean }
  type State = {
    panel: 'settings' | 'blocker' | 'tabs' | 'passwords' | 'search' | 'bookmarks' | 'history' | 'downloads' | 'overview' | 'help'
    help?: any
    passwords?: { logins: Login[]; pageOrigin: string | null; status: string; need: 'new' | 'enter' | null; siteAutofill: string; noSave: boolean; siteLocked: boolean; unlocked: boolean }
    off: string[]
    bar: string
    palettes: [string, string, string][]
    palette: string
    themeStatus: string
    awake: boolean
    downloadDir: string | null
    sync: { dir: string | null; status: string; key: string | null; folders: string[]; picked: string; picks: number; locked: number }
    search: string
    devtoolsAt: string
    searches: [string, string][]
    editView: boolean
    autofill: boolean
    modules: [string, string, boolean][]
    offerSave: boolean
    videoResume: boolean
    sleepAfter: string
    style: string
    iconSet: string
    narrowMode: string
    touch: boolean
    panelWide: boolean
    tabsCompact: boolean
    parked?: boolean
    sleepUsual: [number, number]
    permissions?: [number, string, string, boolean][]
    backup?: string
    journal?: boolean
    install?: { here: boolean; present: boolean; status: string }
    update?: { current: string; found: string | null; notes: string | null; ready: boolean; status: string; busy: boolean } | null
    tabs: { id: number; title: string; url: string; icon: string; private: boolean; sound: 'playing' | 'muted' | null; pinned: boolean }[]
    private: boolean
    active: number
    groups: [number, string][]
    group: number
    theme: string
    overviewLayout: string
    fx: { on: boolean; glass: number; sheen: number; speed: string }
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
  const sleeps = [['auto', 'Как сейчас'], ['15', '15 мин'], ['30', '30 мин'], ['60', '60 мин'], ['never', 'Никогда']] as const
  const styles = [['strict', 'Строгий'], ['soft', 'Мягкий'], ['arch', 'Собранный']] as const
  const iconSets = [['strict', 'Тонкие'], ['soft', 'Округлые'], ['arch', 'Чертёж']] as const
  const narrows = [['auto', 'Сам'], ['off', 'Обычный'], ['on', 'Узкий']] as const
  const speeds = [['fast', 'Быстро'], ['normal', 'Обычно'], ['smooth', 'Плавно']] as const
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

  function open(cmd = 'new') {
    send(cmd)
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

  // То же меню, что у вкладки в ряду.
  function menu(e: MouseEvent, id: number) {
    e.preventDefault()
    send('tabMenu', { id })
  }

  // Пароли: показанный живёт здесь и сам прячется.
  let shown: { id: number; password: string } | null = $state(null)
  let wanted = $state('')
  let doomed = $state(0)
  let entry = $state({ url: '', username: '', password: '' })
  let logins = $derived(s?.passwords?.logins ?? [])
  let here = $derived(logins.filter((l) => l.here))
  let others = $derived(logins.filter((l) => !l.here && `${l.origin} ${l.username}`.toLowerCase().includes(wanted.toLowerCase())))
  const site = (origin: string) => origin.replace('https://', '')
  let hide: ReturnType<typeof setTimeout>

  let master = $state('')
  let repeat = $state('')
  let mismatch = $state(false)

  function unlock(e: SubmitEvent) {
    e.preventDefault()
    mismatch = s?.passwords?.need === 'new' && master !== repeat
    if (mismatch) return
    send('pwMaster', { password: master })
    master = repeat = ''
  }

  async function loadTheme(e: Event & { currentTarget: HTMLInputElement }) {
    const input = e.currentTarget
    const file = input.files?.[0]
    if (file) send('themeImport', { text: file.size <= 16 * 1024 ? await file.text() : ' '.repeat(16 * 1024 + 1) })
    input.value = ''
  }

  // Значки приходят по одному разу, дальше по метке.
  let icon: Record<string, string> = $state({})

  let syncDir = $state('')
  let syncKey = $state('')
  let asked = false
  // Где лежит Google Диск, ищем, только когда открыли настройки.
  $effect(() => {
    if (s?.panel !== 'settings' || s.sync.dir || asked) return
    asked = true
    send('syncFolders')
  })
  let folder = $derived(syncDir || s?.sync.folders[0] || '')
  // Выбранное в окне Windows заменяет то, что стояло, — один раз: потом можно взять другую.
  let picks = 0
  $effect(() => {
    if (!s || s.sync.picks === picks) return
    picks = s.sync.picks
    syncDir = s.sync.picked
  })

  // Что разрешено сайтам, спрашиваем у WebView2 при каждом открытии настроек.
  let listed = false
  $effect(() => {
    const open = s?.panel === 'settings'
    if (open && !listed) send('permList')
    listed = !!open
  })

  // Копия своих данных: пароль не остаётся в поле дольше, чем нужен.
  let copy = $state('')
  let again = $state('')
  let differ = $state('')
  function saveCopy() {
    if (copy !== again) return void (differ = 'Пароли в двух полях разные')
    differ = ''
    send('bkSave', { password: copy })
    copy = again = ''
  }
  async function loadCopy(e: Event & { currentTarget: HTMLInputElement }) {
    const input = e.currentTarget
    const file = input.files?.[0]
    if (!file) return
    if (!copy) {
      differ = 'Сначала впишите пароль копии в первое поле'
    } else {
      differ = ''
      send('bkLoad', { password: copy, text: file.size <= 20 * 1024 * 1024 ? await file.text() : '' })
      copy = again = ''
    }
    // Тот же файл можно выбрать ещё раз.
    input.value = ''
  }

  let clearing = $state(false)
  // Выгрузка паролей — со второго нажатия.
  let exporting = $state(false)
  async function load(e: Event & { currentTarget: HTMLInputElement }) {
    const input = e.currentTarget
    const file = input.files?.[0]
    if (file) send('pwImport', { text: file.size <= 5 * 1024 * 1024 ? await file.text() : '' })
    input.value = ''
  }

  function add(e: SubmitEvent) {
    e.preventDefault()
    send('pwAdd', entry)
    if (entry.password) entry = { url: '', username: '', password: '' }
  }

  function remove(id: number) {
    // Удаление со второго нажатия.
    if (doomed !== id) return void (doomed = id)
    doomed = 0
    send('pwDelete', { id })
  }

  host.addEventListener('message', (e: MessageEvent) => {
    Object.assign(icon, e.data.icons)
    // Ответы библиотеке разбирает она сама.
    if (e.data.reply || e.data.renameGroup !== undefined) return
    if (!e.data.reveal) {
      s = e.data as State
      for (const key in icon) if (!s.tabs.some((t) => t.icon === key)) delete icon[key]
      return
    }
    shown = e.data.reveal
    clearTimeout(hide)
    hide = setTimeout(() => (shown = null), 30_000)
  })
  send('ready')

  const set = (key: string, value: string) => send('set', { key, value })
  // Панели справа: у них кнопки «шире» и «закрыть» на одном месте.
  const RIGHT = ['settings', 'blocker', 'passwords', 'bookmarks', 'history', 'downloads']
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

  // Панель спрятана, но ещё не закрыта: проверки считают её закрытой.
  $effect(() => void document.documentElement.toggleAttribute('data-parked', !!s?.parked))
  // Спрятали: в следующий раз всё с чистого листа, пароли в полях не держим.
  $effect(() => {
    if (!s?.parked) return
    query = master = repeat = copy = again = differ = wanted = ''
    picked = doomed = 0
    shown = typed = null
    entry = { url: '', username: '', password: '' }
  })
  // Список не создаётся заново, поэтому курсор в поиск возвращаем сами.
  let wasParked = false
  $effect(() => {
    const parked = !!s?.parked
    if (wasParked && !parked) document.getElementById('search')?.focus()
    wasParked = parked
  })
</script>

<svelte:window onkeydown={(e) => e.key === 'Escape' && send('panel')} />

<main class:ready={!!s} class:left={s?.panel === 'tabs'} class:palette={s?.panel === 'search'} class:overview={s?.panel === 'overview'} class:help={s?.panel === 'help'}>
  {#if s && (RIGHT.includes(s.panel ?? '') || (look.narrow && s.panel === 'tabs'))}
    <div class="panelbar">
      {#if !look.narrow}
        <button id="panel-wide" title={s.panelWide ? 'Вернуть обычную ширину панели' : 'Расширить панель в полтора раза'} aria-pressed={s.panelWide} onclick={() => set('panel_wide', s!.panelWide ? 'off' : 'on')}><Icon name={s.panelWide ? 'narrow' : 'widen'} /></button>
      {/if}
      <button id="panel-close" title="Закрыть панель (Esc)" onclick={() => send('panel')}><Icon name="close" /></button>
    </div>
  {/if}
  {#if s && (s.panel === 'search' || s.panel === 'bookmarks' || s.panel === 'history' || s.panel === 'downloads')}
    {#key s.panel}<Library panel={s.panel} />{/key}
  {:else if s?.panel === 'help'}
    {#if s.help}<Help sections={s.help} />{/if}
  {:else if s?.panel === 'overview'}
    <Overview tabs={s.tabs} active={s.active} groups={s.groups} group={s.group} icons={icon} layout={s.overviewLayout} />
  {:else if s?.panel === 'tabs' && s.tabsCompact && !look.narrow}
    <div class="slim">
      <button id="tabs-size" title="Список с названиями" onclick={() => set('tabs_compact', 'off')}><span class="mirror"><Icon name="widen" /></span></button>
      <Groups groups={s.groups} current={s.group} compact />
      {#each s.tabs as t (t.id)}
        <div class="slim-tab" class:active={t.id === s.active} class:private={t.private} oncontextmenu={(e) => menu(e, t.id)} role="presentation">
          <button class="name" title={`${t.private ? 'Приватная: ' : ''}${label(t)}`} onclick={() => choose(t.id)} onauxclick={(e) => e.button === 1 && send('close', { id: t.id })}>
            {#if t.private}<Icon name="incognito" />{:else if icon[t.icon]}<img src={icon[t.icon]} alt="" />{:else}<b>{label(t)[0].toUpperCase()}</b>{/if}
          </button>
          {#if t.sound}<Sound id={t.id} state={t.sound} />{/if}
          {#if !t.pinned}<button class="x" title={`Закрыть: ${label(t)}`} onclick={() => send('close', { id: t.id })}><Icon name="close" size={10} /></button>{/if}
        </div>
      {/each}
      <button id="new-tab" title="Новая вкладка (Ctrl+T)" onclick={() => open()}><Icon name="plus" /></button>
    </div>
  {:else if s?.panel === 'tabs'}
    <h2>Вкладки{#if !look.narrow}<button id="tabs-size" title="Только значки" onclick={() => set('tabs_compact', 'on')}><span class="mirror"><Icon name="narrow" /></span></button>{/if}</h2>
    <div class="chips"><Groups groups={s.groups} current={s.group} /><GroupName groups={s.groups} /></div>
    <input id="search" placeholder="Поиск по вкладкам" spellcheck="false" bind:value={query} oninput={() => (picked = 0)} onkeydown={search} use:focus />
    <ul>
      {#each found as t, i (t.id)}
        <li class="tab" class:active={t.id === s.active} class:picked={query !== '' && i === picked} oncontextmenu={(e) => menu(e, t.id)}>
          <button class="name" title={t.private ? `Приватная: ${t.url}` : t.url} onclick={() => choose(t.id)} onauxclick={(e) => e.button === 1 && send('close', { id: t.id })}>
            {#if t.private}<i class="mask"><Icon name="incognito" size={14} /></i>{:else if icon[t.icon]}<img src={icon[t.icon]} alt="" />{:else}<i></i>{/if}
            <span>{label(t)}</span>
          </button>
          {#if t.sound}<Sound id={t.id} state={t.sound} />{/if}
          {#if t.pinned}<small title="Закреплённая: открепить — правой кнопкой">закреплена</small>{:else}<button class="x" title="Закрыть" onclick={() => send('close', { id: t.id })}><Icon name="close" size={12} /></button>{/if}
        </li>
      {/each}
    </ul>
    <button class="wide" id="new-tab" onclick={() => open()}><Icon name="plus" size={14} /> Новая вкладка</button>
    <button class="wide" id="new-private" title="Ctrl+Shift+N: без истории, паролей и следов после закрытия" onclick={() => open('newPrivate')}><Icon name="incognito" size={14} /> Приватная вкладка</button>
  {:else if s?.panel === 'passwords'}
    <h2>Пароли</h2>
    {#snippet rows(list: Login[])}
      <ul>
        {#each list as l (l.id)}
          <li class="login">
            <span>{#if l.locked}<b title="Под мастер-паролем"><Icon name="lock" size={14} /> </b>{/if}{l.username || '(без имени)'}<small>{site(l.origin)}</small>{#if shown?.id === l.id}<code>{shown.password}</code>{/if}</span>
            {#if l.here}<button class="fill" title="Заполнить форму (Ctrl+Shift+L)" onclick={() => send('pwFill', { id: l.id })}>Заполнить</button>{/if}
            <button class="show" title="Показать" onclick={() => (shown?.id === l.id ? (shown = null) : send('pwShow', { id: l.id }))}><Icon name="eye" /></button>
            <button class="copy" title="Копировать пароль" onclick={() => send('pwCopy', { id: l.id })}><Icon name="copy" /></button>
            <button class="del" class:sure={doomed === l.id} title={doomed === l.id ? 'Нажмите ещё раз, чтобы удалить' : 'Удалить'} onclick={() => remove(l.id)}><Icon name="close" size={12} /></button>
          </li>
        {/each}
      </ul>
    {/snippet}
    <!-- Всегда на виду, даже если список прокручен. -->
    <div class="ask">
      {#if s.passwords?.need}
        <form onsubmit={unlock}>
          <p>{s.passwords.need === 'new' ? 'Придумайте мастер-пароль, чтобы смотреть и копировать пароли. Не забудьте его: восстановить нельзя.' : 'Введите мастер-пароль'}</p>
          <input id="pw-master" type="password" placeholder="Мастер-пароль" bind:value={master} use:focus />
          {#if s.passwords.need === 'new'}<input id="pw-repeat" type="password" placeholder="Ещё раз" bind:value={repeat} />{/if}
          {#if mismatch}<p>Пароли не совпали</p>{/if}
          <button class="wide" id="pw-unlock">{s.passwords.need === 'new' ? 'Задать' : 'Открыть'}</button>
          <button class="wide" type="button" onclick={() => send('pwCancel')}>Отмена</button>
        </form>
      {/if}
      {#if s.passwords?.status}<p id="pw-status">{s.passwords.status}</p>{/if}
      {#if s.passwords?.unlocked}<button class="wide" id="pw-lock-now" title="Иначе запрётся само через 5 минут" onclick={() => ((shown = null), send('pwLockNow'))}><Icon name="lock" size={14} /> Запереть сейчас</button>{/if}
    </div>
    {#if s.passwords?.pageOrigin}
      <h3>Для {site(s.passwords.pageOrigin)}</h3>
      {#if here.length}{@render rows(here)}{:else}<p>Сохранённых нет.</p>{/if}
      {#if here.length > 1}<p>Записей несколько: сами не подставляются, выберите нужную.</p>{/if}
      {#if !s.private}
      <label><input type="checkbox" id="pw-lock" checked={s.passwords.siteLocked} onclick={(e) => (e.preventDefault(), send('pwProtect', { on: !s?.passwords?.siteLocked }))} />Только с мастер-паролем</label>
      <label class="pick">Подставлять сам на этом сайте
        <select id="pw-autofill" value={s.passwords.siteAutofill} onchange={(e) => send('pwSite', { autofill: e.currentTarget.value })}>
          <option value="">Как в настройках</option>
          <option value="on">Да</option>
          <option value="off">Нет</option>
        </select>
      </label>
      <label><input type="checkbox" id="pw-nosave" checked={s.passwords.noSave} onchange={(e) => send('pwNoSave', { on: e.currentTarget.checked })} />Не предлагать сохранять здесь</label>
      {/if}
    {/if}
    {#if logins.length > here.length}
      <h3>Остальные</h3>
      <input id="pw-search" placeholder="Поиск по сайту и имени" spellcheck="false" bind:value={wanted} />
      {@render rows(others.slice(0, 100))}
    {/if}
    {#if logins.length}
      <button class="wide" id="pw-export" onclick={() => (exporting ? send('pwExport') : null, (exporting = !exporting))}>{exporting ? 'Да, выгрузить открытым текстом' : 'Выгрузить все пароли в файл…'}</button>
    {/if}
    <h3>Добавить</h3>
    <label class="file">Загрузить CSV из Chrome, Edge или Firefox<input type="file" id="pw-file" accept=".csv" onchange={load} /></label>
    <form onsubmit={add}>
      <input id="pw-url" placeholder="Сайт" spellcheck="false" bind:value={entry.url} />
      <input id="pw-user" placeholder="Имя или почта" spellcheck="false" bind:value={entry.username} />
      <input id="pw-pass" type="password" placeholder="Пароль" bind:value={entry.password} />
      <button class="wide" id="pw-add">Сохранить</button>
    </form>
  {:else if s?.panel === 'settings'}
    <h2>Настройки</h2>
    {#snippet updates(u: NonNullable<State['update']>)}
      <fieldset id="update">
        <legend>Обновление</legend>
        <p>Стоит версия {u.current}.</p>
        {#if u.status}<p id="update-status">{u.status}</p>{/if}
        {#if u.ready}
          <button class="wide" id="app-restart" onclick={() => send('appRestart')}>Перезапустить сейчас</button>
        {:else if u.found}
          {#if u.notes}<p class="notes">{u.notes}</p>{/if}
          <button class="wide" id="app-apply" disabled={u.busy} onclick={() => send('appApply')}>Скачать и установить {u.found}</button>
        {:else}
          <button class="wide" id="app-check" disabled={u.busy} onclick={() => send('appCheck')}>Проверить обновление</button>
        {/if}
      </fieldset>
    {/snippet}
    <!-- Всегда наверху: блок не должен перепрыгивать, когда после проверки нашлась новая версия. -->
    {#if s.update}{@render updates(s.update)}{/if}
    <button class="wide" id="open-help" title="F1" onclick={() => send('panel', { kind: 'help' })}>Справка</button>
    <!-- Не fieldset: проверки считают наборы полей по порядку. -->
    <div class="box" id="appearance">
      <h3>Оформление</h3>
      <Choice id="style" label="Стиль" options={styles} value={s.style} pick={(v) => set('style', v)} />
      <span>Значки</span>
      <Choice id="icon-set" label="Значки" options={iconSets} value={s.iconSet} pick={(v) => set('icon_set', v)} />
      <label><input type="checkbox" id="touch" checked={s.touch} onchange={(e) => set('touch', e.currentTarget.checked ? 'on' : 'off')} />Крупные кнопки (под палец)</label>
      <span>Вид окна (узкий — как на телефоне; «Сам» — когда окно уже 600 точек)</span>
      <Choice id="narrow" label="Вид окна" options={narrows} value={s.narrowMode} pick={(v) => set('narrow', v)} />
      <p>Цвета</p>
      <select id="palette" aria-label="Цвета" value={s.palette} onchange={(e) => send('palette', { key: e.currentTarget.value })}>
        {#each [...new Set(s.palettes.map((p) => p[2]))] as group (group)}
          <optgroup label={group}>
            {#each s.palettes.filter((p) => p[2] === group) as [key, name] (key)}<option value={key}>{name}</option>{/each}
          </optgroup>
        {/each}
      </select>
      <label class="file">Загрузить тему из файла<input type="file" id="theme-file" accept=".json" onchange={loadTheme} /></label>
      {#if s.themeStatus}<p id="theme-status">{s.themeStatus}</p>{/if}
      <label><input type="checkbox" id="effects" checked={s.fx.on} onchange={(e) => set('effects', e.currentTarget.checked ? 'on' : 'off')} />Стекло и анимации</label>
      {#if s.fx.on}
        <label class="range">Сила стекла <b>{s.fx.glass}%</b><input type="range" id="glass" min="0" max="100" step="5" value={s.fx.glass} onchange={(e) => set('glass', e.currentTarget.value)} /></label>
        <label class="range">Яркость бликов <b>{s.fx.sheen}%</b><input type="range" id="sheen" min="0" max="100" step="5" value={s.fx.sheen} onchange={(e) => set('sheen', e.currentTarget.value)} /></label>
        <p>Скорость переходов</p>
        <Choice id="speed" label="Скорость переходов" options={speeds} value={s.fx.speed} pick={(v) => set('speed', v)} />
        <p>Стекло — только в окнах самого браузера: открытую страницу сайта размыть нельзя.</p>
      {:else}
        <p>Выключено: так браузер занимает меньше памяти.</p>
      {/if}
    </div>
    <div class="box" id="sleeping">
      <h3>Усыплять вкладки</h3>
      <Choice id="sleep-after" label="Через сколько усыплять вкладки" options={sleeps} value={s.sleepAfter} pick={(v) => set('sleep_after', v)} />
      <p id="sleep-note">
        {#if s.sleepAfter === 'auto'}Неактивная вкладка засыпает через {s.sleepUsual[0]} мин и выгружается из памяти через {s.sleepUsual[1]}.
        {:else if s.sleepAfter === 'never'}Вкладки не засыпают и не выгружаются сами: памяти уходит больше всего.
        {:else}Засыпает через {s.sleepAfter} мин, выгружается ещё через столько же. Памяти уходит больше, чем «Как сейчас».{/if}
      </p>
      <p>Не усыпляются: закреплённые, со звуком и отмеченные «Не усыплять этот сайт». Ушли из группы — её вкладки выгружаются сразу.</p>
    </div>
    <label><input type="checkbox" id="video-resume" checked={s.videoResume} onchange={(e) => set('video_resume', e.currentTarget.checked ? 'on' : 'off')} />Запоминать место в видео</label>
    <p>Если вкладка выгружалась из памяти или браузер перезапускали, видео откроется на том же месте, на паузе.</p>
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
    <fieldset>
      <legend>Вид</legend>
      <label><input type="checkbox" id="bar-bottom" checked={s.bar === 'bottom'} onchange={(e) => set('bar', e.currentTarget.checked ? 'bottom' : 'top')} />Адресная панель снизу</label>
      <button class="wide" id="view-edit" onclick={() => send('viewEdit', { on: !s!.editView })}>{s.editView ? 'Закончить изменение' : 'Изменить вид…'}</button>
      {#if s.editView}<p>Тащите кнопки мышью. Крестик прячет кнопку, плюс возвращает. Закрытие настроек заканчивает изменение.</p>{/if}
      <button class="wide" id="view-all" onclick={() => send('toolbar', { order: '' })}>Показать все кнопки</button>
      <button class="wide" id="view-reset" onclick={() => send('lookReset')}>Вернуть как было</button>
    </fieldset>
    <fieldset>
      <legend>Инструменты разработчика</legend>
      <select id="devtools-at" value={s.devtoolsAt} onchange={(e) => set('devtools', e.currentTarget.value)}>
        <option value="right">Справа от страницы</option>
        <option value="window">Отдельным окном</option>
      </select>
    </fieldset>
    <fieldset>
      <legend>Поиск из адресной строки</legend>
      <select id="search-engine" value={s.search} onchange={(e) => set('search', e.currentTarget.value)}>
        {#each s.searches as [key, name] (key)}<option value={key}>{name}</option>{/each}
      </select>
    </fieldset>
    <fieldset>
      <legend>Папка загрузок</legend>
      <p class="path" id="download-dir">{s.downloadDir ?? ''}</p>
      <button class="wide" id="download-pick" onclick={() => send('pickDownloads')}>Выбрать папку…</button>
    </fieldset>
    {#if s.install}
    <fieldset>
      <legend>Программа на этом компьютере</legend>
      {#if !s.install.here}
        <p>Появится в меню «Пуск», можно будет сделать браузером по умолчанию. Права администратора не нужны.</p>
        <button class="wide" id="install" onclick={() => send('install')}>{s.install.present ? 'Заменить установленную этой' : 'Установить на этот компьютер'}</button>
      {/if}
      {#if s.install.present}
        <button class="wide" id="default-app" onclick={() => send('defaultApp')}>Сделать браузером по умолчанию…</button>
        <p>Удалить можно в «Параметры Windows → Приложения». Избранное и пароли при этом останутся.</p>
      {/if}
      {#if s.install.status}<p id="install-status">{s.install.status}</p>{/if}
    </fieldset>
    {/if}
    <fieldset>
      <legend>Синхронизация</legend>
      <p>Переносятся избранное, быстрый доступ, настройки, пароли и история. Очистка истории убирает её и на других компьютерах.</p>
      {#if s.sync.dir}
        <p class="path">{s.sync.dir}</p>
        <button class="wide" id="sync-now" onclick={() => send('syncNow')}>Синхронизировать сейчас</button>
        {#if s.sync.key}
          <p>Ключ для второго компьютера. Не кладите его в ту же папку Диска.</p>
          <p class="code" id="sync-code">{s.sync.key}</p>
          <button class="wide" onclick={() => send('syncCopyKey')}>Копировать ключ</button>
        {:else}
          <button class="wide" id="sync-show" onclick={() => send('syncShowKey')}>Показать ключ</button>
        {/if}
        <button class="wide" id="sync-off" onclick={() => send('syncOff')}>Отключить</button>
        {#if s.sync.locked}<p>Пароли под мастер-паролем ({s.sync.locked}) не переносятся.</p>{/if}
      {:else}
        <p>Избранное, настройки и пароли — через папку, например Google Диска.</p>
        <p class="path" id="sync-dir">{folder ? `Папка: ${folder}` : 'Папка не выбрана'}</p>
        {#each s.sync.folders.filter((d) => d !== folder) as dir (dir)}
          <button class="wide path" onclick={() => (syncDir = dir)}>Взять {dir}</button>
        {/each}
        <button class="wide" id="sync-pick" onclick={() => send('syncPick', { dir: folder })}>Выбрать папку…</button>
        <button class="wide" id="sync-create" onclick={() => send('syncCreate', { dir: folder })}>Первый компьютер: создать ключ</button>
        <input id="sync-key" placeholder="Ключ с первого компьютера" bind:value={syncKey} autocomplete="off" spellcheck="false" />
        <button class="wide" id="sync-join" onclick={() => send('syncJoin', { dir: folder, key: syncKey })}>Второй компьютер: подключить</button>
      {/if}
      {#if s.sync.status}<p id="sync-status">{s.sync.status}</p>{/if}
    </fieldset>
    <fieldset id="permissions">
      <legend>Разрешения сайтов</legend>
      {#if !s.permissions?.length}<p>Пока ничего не запоминали: когда сайт попросит камеру, микрофон, место или уведомления, вопрос появится сверху.</p>{/if}
      <ul>
        {#each s.permissions ?? [] as [kind, site, name, allowed] (`${kind} ${site}`)}
          <li>
            <span>{site.replace('https://', '').replace(/\/$/, '')}<small>{name}: {allowed ? 'разрешено' : 'запрещено'}</small></span>
            <button class="fill" title="В следующий раз сайт спросит снова" onclick={() => send('permForget', { kind, site })}>Забыть</button>
          </li>
        {/each}
      </ul>
    </fieldset>
    <fieldset id="backup">
      <legend>Копия всех данных</legend>
      <p>Избранное, настройки и пароли — в один файл под вашим паролем: на случай поломки или для другого компьютера.</p>
      <input id="bk-pass" type="password" placeholder="Пароль копии (от 8 знаков)" bind:value={copy} autocomplete="new-password" />
      <input id="bk-repeat" type="password" placeholder="Ещё раз, для новой копии" bind:value={again} autocomplete="new-password" />
      <button class="wide" id="bk-save" onclick={saveCopy}>Сохранить копию в «Загрузки»</button>
      <label class="file">Восстановить из копии…<input type="file" id="bk-file" accept=".mwb" onchange={loadCopy} /></label>
      <p>Для восстановления впишите пароль копии в первое поле и выберите файл. Своё при этом не удаляется. История в копию не входит.</p>
      {#if differ || s.backup}<p id="bk-status">{differ || s.backup}</p>{/if}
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
    <fieldset>
      <legend>Модули</legend>
      {#each s.modules as [id, title, on] (id)}
        <label><input type="checkbox" id="mod-{id}" checked={on} onchange={(e) => set(`mod_${id}`, e.currentTarget.checked ? 'on' : 'off')} />{title}</label>
      {/each}
      <p>Выключенный ничего не пишет и не занимает память. Сохранённое остаётся.</p>
    </fieldset>
    {#if !s.off.includes('passwords')}
    <fieldset>
      <legend>Пароли</legend>
      <label><input type="checkbox" id="autofill" checked={s.autofill} onchange={(e) => set('autofill', e.currentTarget.checked ? 'on' : 'off')} />Подставлять самим, если пароль на сайте один</label>
      <label><input type="checkbox" id="offer-save" checked={s.offerSave} onchange={(e) => set('offer_save', e.currentTarget.checked ? 'on' : 'off')} />Предлагать сохранить после входа</label>
    </fieldset>
    <button class="wide" id="open-passwords" onclick={() => send('panel', { kind: 'passwords' })}><Icon name="key" size={14} /> Пароли…</button>
    {/if}
    {#if s.journal}
      <button class="wide" id="journal" title="Что ломалось: без адресов и паролей" onclick={() => send('journal')}>Открыть журнал ошибок…</button>
    {/if}
    <button class="wide" title="Ctrl+P" onclick={print}><Icon name="print" size={14} /> Печать…</button>
    <button class="wide" id="clear-data" onclick={() => (clearing ? send('clearData') : null, (clearing = !clearing))}>{clearing ? 'Да: выйти из всех сайтов и очистить' : 'Очистить cookies и кэш…'}</button>
  {:else if s?.panel === 'blocker'}
    <h2>Блокировщик</h2>
    {#if s.site && s.private}
      <p>Приватная вкладка: настройки этого сайта не меняются и не запоминаются.</p>
      <p>Заблокировано на странице: {s.blocked}</p>
    {:else if s.site}
      <p><b>{s.siteRule ? s.siteRule[0] : s.site}</b> и поддомены</p>
      <select id="site-level" value={s.siteRule?.[1] ?? ''} onchange={(e) => send('siteLevel', { level: e.currentTarget.value })}>
        <option value="">Как в настройках</option>
        {#each levels as [value, text] (value)}<option {value}>{text}</option>{/each}
      </select>
      <label><input type="checkbox" id="pause" checked={s.paused} onchange={(e) => send('pause', { on: e.currentTarget.checked })} />Пауза до перезапуска</label>
      <p>Заблокировано на странице: {s.blocked}</p>
      <label><input type="checkbox" id="awake" checked={s.awake} onchange={(e) => send('awake', { on: e.currentTarget.checked })} />Не усыплять этот сайт (мессенджер, почта)</label>
    {:else}
      <p>Откройте сайт, чтобы настроить защиту для него.</p>
    {/if}
    <h3>Журнал</h3>
    <input id="filter" placeholder="Поиск в журнале" bind:value={filter} spellcheck="false" />
    <ul>
      {#each log as [at, site, domain, kind, list], i (i)}
        <li title={`${list}\nна ${site}, ${kind}`}>
          <span>{domain}<small>{time(at)} · {list.split(':')[0]}</small></span>
          <button title="Всегда разрешать этот домен" onclick={() => send('allow', { domain })}><Icon name="check" size={14} /></button>
        </li>
      {/each}
    </ul>
    <button class="wide" onclick={() => send('clearLog')}>Очистить журнал</button>
  {/if}
</main>

<style>
  .panelbar {
    position: fixed;
    top: 6px;
    right: 12px;
    z-index: 2;
    display: flex;
    gap: 2px;
    background: var(--surface);
  }
  .panelbar button {
    min-width: 30px;
    height: 30px;
  }
  .mirror {
    display: inline-flex;
    transform: scaleX(-1);
  }
  h2 #tabs-size {
    float: right;
  }
  main.left:has(.slim) {
    padding: 6px 0;
  }
  .slim {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 4px;
    overflow-y: auto;
    min-height: 0;
  }
  .slim button {
    flex: none;
  }
  .slim-tab {
    position: relative;
    border: 1px solid transparent;
    border-radius: 8px;
  }
  .slim-tab.active {
    border-color: var(--border);
    background: var(--hover);
  }
  .slim-tab.private {
    border-bottom-color: #8b5fd0;
  }
  .slim-tab .name {
    display: grid;
    place-items: center;
    width: 34px;
    height: 32px;
    padding: 0;
    border: 0;
    background: none;
  }
  .slim-tab img {
    width: 16px;
    height: 16px;
  }
  .slim-tab .x {
    position: absolute;
    top: -3px;
    right: -5px;
    padding: 1px;
    visibility: hidden;
  }
  .slim-tab:hover .x {
    visibility: visible;
  }
  .chips :global(.groups) {
    flex-wrap: wrap;
  }
  .notes {
    white-space: pre-line;
  }
  .path,
  .code {
    overflow-wrap: anywhere;
    user-select: text;
  }
  .code {
    font: 15px monospace;
  }
  main {
    box-sizing: border-box;
    height: 100vh;
    padding: 0 12px 12px;
    overflow-y: auto;
    scrollbar-width: thin;
    background: var(--surface);
    border-left: 1px solid var(--border);
  }
  main.overview,
  main.help {
    border: 0;
    padding: 0 16px 16px;
  }
  main.help {
    display: flex;
    flex-direction: column;
    overflow: hidden;
  }
  main.palette {
    padding-top: 12px;
    border: 1px solid var(--border);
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
    font-style: normal;
  }
  #backup input[type='password'],
  form input,
  #pw-search {
    box-sizing: border-box;
    width: 100%;
    margin-top: 4px;
    background: var(--field);
    border: 1px solid var(--border);
    border-radius: 6px;
    padding: 4px 6px;
    user-select: text;
  }
  .pick {
    display: block;
  }
  .ask {
    position: sticky;
    top: 0;
    background: var(--surface);
  }
  .login code {
    display: block;
    overflow-wrap: anywhere;
    user-select: text;
  }
  .del.sure {
    background: #c42b1c;
    color: #fff;
  }
  /* Само поле выбора прячем: вся надпись работает кнопкой. */
  .file {
    justify-content: center;
    box-sizing: border-box;
    padding: 6px 8px;
    border: 1px solid var(--border);
    border-radius: var(--radius);
    text-align: center;
    cursor: pointer;
  }
  .file:hover {
    background: var(--field);
  }
  .file input {
    position: absolute;
    width: 1px;
    height: 1px;
    opacity: 0;
  }
  .box {
    margin: 8px 0 12px;
    padding: 0 8px 8px;
    border: 1px solid var(--border);
    border-radius: var(--radius);
  }
  .box h3 {
    margin: 8px 0 4px;
  }
  .box p {
    margin: 6px 0 4px;
  }
  .range {
    flex-wrap: wrap;
    justify-content: space-between;
  }
  .range input {
    width: 100%;
    margin: 0;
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
  li button.fill {
    width: auto;
    border: 1px solid var(--border);
  }
</style>
