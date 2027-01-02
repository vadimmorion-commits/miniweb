<script lang="ts">
  import { host, send } from './host'
  import Library from './Library.svelte'
  import Groups from './Groups.svelte'
  import GroupName from './GroupName.svelte'
  import Overview from './Overview.svelte'
  import Help from './Help.svelte'
  import Choice from './Choice.svelte'
  import Subs from './Subs.svelte'
  import Sound from './Sound.svelte'
  import Icon from './Icon.svelte'
  import { toolNames } from './tools'
  import { look } from './look.svelte'

  type List = { id: string; title: string; on: boolean; date: number | null }
  type Login = { id: number; origin: string; username: string; locked: boolean; here: boolean; near: boolean }
  type State = {
    panel: 'settings' | 'blocker' | 'tabs' | 'passwords' | 'search' | 'bookmarks' | 'history' | 'downloads' | 'subs' | 'overview' | 'help'
    subs?: any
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
    translate: string
    devtoolsAt: string
    searches: [string, string][]
    editView: boolean
    toolbar: [string, boolean][]
    extra: string[]
    autofill: boolean
    modules: [string, string, boolean][]
    offerSave: boolean
    videoResume: boolean
    noShorts: boolean
    sleepAfter: string
    style: string
    iconSet: string
    narrowMode: string
    touch: boolean
    uiScale?: '100' | '115' | '125'
    scale?: number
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
    fx: { on: boolean; glass: number; sheen: number; speed: string; blur?: number; sat?: number; rim?: number; shadow?: number }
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
  const scales = [['100', '100%'], ['115', '115%'], ['125', '125%']] as const
  const speeds = [['fast', 'Быстро'], ['normal', 'Обычно'], ['smooth', 'Плавно']] as const
  const places = [['top', 'Сверху'], ['left', 'Слева'], ['right', 'Справа'], ['hidden', 'Скрытые']] as const
  const levels = [['off', 'Выключена'], ['basic', 'Базовая'], ['standard', 'Стандартная'], ['max', 'Максимальная']] as const

  const FX_DEFAULTS = { glass: 65, blur: 16, sat: 145, sheen: 55, rim: 50, shadow: 40, speed: 'normal' } as const
  type FxKey = 'glass' | 'blur' | 'sat' | 'sheen' | 'rim' | 'shadow'
  const FX_VARS: Record<FxKey, [string, (v: number) => string]> = {
    glass: ['--glass', (v) => `${v / 100}`],
    blur: ['--blur-px', (v) => `${v}px`],
    sat: ['--sat', (v) => `${v}%`],
    sheen: ['--shine', (v) => `${v / 100}`],
    rim: ['--rim', (v) => `${v / 100}`],
    shadow: ['--shadow', (v) => `${v / 100}`],
  }

  let s: State | null = $state(null)
  // Пока человек набирает правила, приходящее состояние их не затирает.
  let typed: string | null = $state(null)
  let filter = $state('')
  let log = $derived((s?.log ?? []).filter((e) => !filter || `${e[1]} ${e[2]} ${e[4]}`.toLowerCase().includes(filter.toLowerCase())))

  // Пока ползунок тащат, меняется только вид; настройку сохраняем, когда отпустили.
  let drag = $state<Partial<Record<FxKey, number>>>({})
  const fxValue = (key: FxKey) => drag[key] ?? s?.fx[key] ?? FX_DEFAULTS[key]

  function preview(key: FxKey, value: number) {
    drag[key] = value
    const [name, text] = FX_VARS[key]
    document.documentElement.style.setProperty(name, text(value))
  }

  function resetGlass() {
    drag = {}
    for (const key of Object.keys(FX_VARS) as FxKey[]) set(key, String(FX_DEFAULTS[key]))
    set('speed', FX_DEFAULTS.speed)
  }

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
  // Запись, которую сейчас меняют. Пустой пароль — оставить прежний.
  let edited: { id: number; username: string; password: string } | null = $state(null)
  // Придуманный пароль показываем: его не набирали, иначе не узнать.
  let madeUp = $state(false)
  let entry = $state({ url: '', username: '', password: '' })
  let logins = $derived(s?.passwords?.logins ?? [])
  let here = $derived(logins.filter((l) => l.here))
  let near = $derived(logins.filter((l) => l.near))
  let others = $derived(logins.filter((l) => !l.here && !l.near && `${l.origin} ${l.username}`.toLowerCase().includes(wanted.toLowerCase())))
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
  let replace = $state(false)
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
      send('bkLoad', { password: copy, replace, text: file.size <= 20 * 1024 * 1024 ? await file.text() : '' })
      copy = again = ''
      replace = false
    }
    // Тот же файл можно выбрать ещё раз.
    input.value = ''
  }

  // Настройки по разделам. Всё нарисовано сразу, лишнее только спрятано: так поиск видит каждую.
  const sections = [
    ['view', 'Вид', 'стиль цвета значки тема стекло размытие насыщенность грань тень блики скорость крупные кнопки узкий'],
    ['panels', 'Панели и вкладки', 'кнопки панели вкладки сверху слева скрытые поиск инструменты разработчика'],
    ['memory', 'Память и видео', 'усыплять модули видео'],
    ['guard', 'Защита и реклама', 'блокировка реклама фильтры правила разрешения камера микрофон cookies кэш youtube shorts шорты'],
    ['pass', 'Пароли', 'пароль подстановка'],
    ['data', 'Мои данные', 'синхронизация диск копия загрузки'],
    ['about', 'О программе', 'установить по умолчанию журнал печать'],
  ] as const
  let sec: string = $state('')
  let finding = $state('')
  let sought = $derived(finding.trim().toLowerCase())
  let matched = $state(true)
  function go(key: string) {
    sec = key
    finding = ''
    document.querySelector('main')!.scrollTop = 0
  }
  $effect(() => {
    if (s?.panel !== 'settings' || s.parked) sec = finding = ''
  })
  $effect(() => {
    void s
    const want = sought
    let any = false
    for (const e of document.querySelectorAll<HTMLElement>('#settings > [data-sec]:not([data-sec=home])')) {
      const hit = !!want && e.textContent!.toLowerCase().includes(want)
      e.classList.toggle('hit', hit)
      any ||= hit
    }
    matched = any
  })
  // Что выбрано сейчас — видно, не заходя в раздел.
  function now(key: string) {
    const x = s!
    if (key === 'view') return `${styles.find((o) => o[0] === x.style)?.[1]}, ${themes.find((o) => o[0] === x.theme)?.[1].toLowerCase()}`
    if (key === 'panels') return `вкладки: ${places.find((o) => o[0] === x.tabsAt)?.[1].toLowerCase()}`
    if (key === 'memory') return `усыплять: ${sleeps.find((o) => o[0] === x.sleepAfter)?.[1].toLowerCase()}`
    if (key === 'guard') return `блокировка: ${levels.find((o) => o[0] === x.level)?.[1].toLowerCase()}`
    if (key === 'pass') return x.autofill ? 'подставляются сами' : 'подставляются по просьбе'
    if (key === 'data') return x.sync.dir ? 'синхронизация включена' : 'синхронизация выключена'
    return x.update ? `версия ${x.update.current}` : ''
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

  // 16 знаков без похожих друг на друга, с буквами обоих видов, цифрой и знаком.
  function invent() {
    const sets = ['abcdefghijkmnpqrstuvwxyz', 'ABCDEFGHJKLMNPQRSTUVWXYZ', '23456789', '-_!@#%*+?']
    const all = sets.join('')
    const number = (below: number) => {
      const one = new Uint32Array(1)
      // Остаток от деления без отбраковки чаще давал бы первые знаки.
      do crypto.getRandomValues(one)
      while (one[0] >= 2 ** 32 - (2 ** 32 % below))
      return one[0] % below
    }
    for (;;) {
      const made = Array.from({ length: 16 }, () => all[number(all.length)]).join('')
      if (sets.every((set) => [...set].some((c) => made.includes(c)))) return made
    }
  }

  function saveEdit(e: SubmitEvent) {
    e.preventDefault()
    send('pwEdit', { ...edited })
    edited = null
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
      // Спрятанному списку шлют только общее: остальное остаётся прежним до открытия.
      s = (e.data.parked ? { ...s, ...e.data } : e.data) as State
      drag = {}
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
  const RIGHT = ['settings', 'blocker', 'passwords', 'bookmarks', 'history', 'downloads', 'subs']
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
    shown = typed = edited = null
    madeUp = replace = false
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
            {#if l.here || l.near}<button class="fill" title="Заполнить форму (Ctrl+Shift+L)" onclick={() => send('pwFill', { id: l.id })}>Заполнить</button>{/if}
            <button class="show" title="Показать" onclick={() => (shown?.id === l.id ? (shown = null) : send('pwShow', { id: l.id }))}><Icon name="eye" /></button>
            <button class="edit" title="Изменить" onclick={() => ((madeUp = false), (edited = edited?.id === l.id ? null : { id: l.id, username: l.username, password: '' }))}><Icon name="edit" /></button>
            <button class="copy" title="Копировать пароль" onclick={() => send('pwCopy', { id: l.id })}><Icon name="copy" /></button>
            <button class="del" class:sure={doomed === l.id} title={doomed === l.id ? 'Нажмите ещё раз, чтобы удалить' : 'Удалить'} onclick={() => remove(l.id)}><Icon name="close" size={12} /></button>
          </li>
          {#if edited?.id === l.id}
            <li>
              <form class="change" onsubmit={saveEdit}>
                <input class="field-input" id="pw-edit-user" placeholder="Имя или почта" spellcheck="false" bind:value={edited.username} />
                <input class="field-input" id="pw-edit-pass" type={madeUp ? 'text' : 'password'} placeholder="Новый пароль (пусто — прежний)" autocomplete="new-password" spellcheck="false" bind:value={edited.password} />
                <button class="wide" type="button" id="pw-edit-invent" onclick={() => edited && ((edited.password = invent()), (madeUp = true))}>Придумать пароль</button>
                <button class="wide" id="pw-edit-save">Сохранить изменения</button>
              </form>
            </li>
          {/if}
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
      {#if here.length}{@render rows(here)}{:else if !near.length}<p>Сохранённых нет.</p>{/if}
      {#if near.length}<p>С других адресов этого сайта — только по кнопке «Заполнить»:</p>{@render rows(near)}{/if}
      {#if here.length > 1}<p>Записей несколько: сами не подставляются, выберите нужную.</p>{/if}
      {#if !s.private}
      <label class="sw-row"><span>Только с мастер-паролем</span><input type="checkbox" class="toggle" id="pw-lock" checked={s.passwords.siteLocked} onclick={(e) => (e.preventDefault(), send('pwProtect', { on: !s?.passwords?.siteLocked }))} /></label>
      <label class="pick">Подставлять сам на этом сайте
        <select id="pw-autofill" value={s.passwords.siteAutofill} onchange={(e) => send('pwSite', { autofill: e.currentTarget.value })}>
          <option value="">Как в настройках</option>
          <option value="on">Да</option>
          <option value="off">Нет</option>
        </select>
      </label>
      <label class="sw-row"><span>Не предлагать сохранять здесь</span><input type="checkbox" class="toggle" id="pw-nosave" checked={s.passwords.noSave} onchange={(e) => send('pwNoSave', { on: e.currentTarget.checked })} /></label>
      {/if}
    {/if}
    {#if logins.length > here.length + near.length}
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
      <input id="pw-pass" type={madeUp && entry.password ? 'text' : 'password'} placeholder="Пароль" spellcheck="false" bind:value={entry.password} />
      <button class="wide" type="button" id="pw-invent" onclick={() => ((entry.password = invent()), (madeUp = true))}>Придумать пароль</button>
      <button class="wide" id="pw-add">Сохранить</button>
    </form>
  {:else if s?.panel === 'subs' && s.subs}
    <Subs subs={s.subs} />
  {:else if s?.panel === 'settings'}
    <div id="settings" data-open={sec} class:searching={!!sought}>
    {#if sec && !sought}
      <div class="head"><button id="settings-back" onclick={() => go('')}><Icon name="back" size={18} /> Настройки</button></div>
      <h2 class="sub">{sections.find((x) => x[0] === sec)?.[1]}</h2>
    {:else}
      <h2>Настройки</h2>
      <input id="settings-find" type="search" placeholder="Найти настройку" bind:value={finding} spellcheck="false" />
    {/if}
    {#snippet updates(u: NonNullable<State['update']>)}
      <fieldset data-sec="home" id="update" class="card">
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
    <nav data-sec="home">
      {#each sections.filter((x) => x[0] !== 'pass' || !s!.off.includes('passwords')) as [key, title] (key)}
        <button data-go={key} onclick={() => go(key)}><span>{title}<small>{now(key)}</small></span><span class="chev"><Icon name="right" size={18} /></span></button>
      {/each}
    </nav>
    <button data-sec="home" class="wide" id="open-help" title="F1" onclick={() => send('panel', { kind: 'help' })}>Справка</button>
    <!-- Не fieldset: проверки считают наборы полей по порядку. -->
    <div data-sec="view" class="card" id="appearance">
      <h3>Оформление</h3>
      <Choice id="style" label="Стиль" options={styles} value={s.style} pick={(v) => set('style', v)} />
      <span class="sublabel">Значки</span>
      <Choice id="icon-set" label="Значки" options={iconSets} value={s.iconSet} pick={(v) => set('icon_set', v)} />
      <label class="sw-row"><span>Крупные кнопки (под палец)</span><input type="checkbox" class="toggle" id="touch" checked={s.touch} onchange={(e) => set('touch', e.currentTarget.checked ? 'on' : 'off')} /></label>
      <div class="scale-block" class:scale-locked={s.touch} aria-disabled={s.touch}>
        <div class="scale-head">
          <span class="sublabel">Масштаб интерфейса</span>
          {#if s.touch}<span class="hint">Авто: {s.scale}%</span>{/if}
        </div>
        <div class="choice" id="ui-scale" role="group" aria-label="Масштаб интерфейса">
          {#each scales as [key, text] (key)}
            <button type="button" data-choice={key} disabled={s.touch} aria-pressed={String(s.scale ?? 100) === key} onclick={() => set('ui_scale', key)}>{text}</button>
          {/each}
        </div>
        <p class="hint">
          {#if s.touch}В режиме «под палец» выбор отключён: ставится 115% или 125% по ширине окна.
          {:else}Мягко увеличивает текст, кнопки и значки (15–25%); сайты и рамки 1 px не меняются.{/if}
        </p>
      </div>
      <span class="sublabel">Вид окна («Сам» — узкий, если окно уже 600 px)</span>
      <Choice id="narrow" label="Вид окна" options={narrows} value={s.narrowMode} pick={(v) => set('narrow', v)} />
      <p class="sublabel">Цвета</p>
      <select id="palette" aria-label="Цвета" value={s.palette} onchange={(e) => send('palette', { key: e.currentTarget.value })}>
        {#each [...new Set(s.palettes.map((p) => p[2]))] as group (group)}
          <optgroup label={group}>
            {#each s.palettes.filter((p) => p[2] === group) as [key, name] (key)}<option value={key}>{name}</option>{/each}
          </optgroup>
        {/each}
      </select>
      <label class="file">Загрузить тему из файла<input type="file" id="theme-file" accept=".json" onchange={loadTheme} /></label>
      {#if s.themeStatus}<p id="theme-status" class="hint">{s.themeStatus}</p>{/if}
      <div class="divider"></div>
      <label class="sw-row"><span>Стекло и анимации</span><input type="checkbox" class="toggle" id="effects" checked={s.fx.on} onchange={(e) => set('effects', e.currentTarget.checked ? 'on' : 'off')} /></label>
      {#if s.fx.on}
        <label class="range"><span>Сила стекла</span><b>{fxValue('glass')}%</b><input type="range" id="glass" min="0" max="100" step="5" value={fxValue('glass')} oninput={(e) => preview('glass', Number(e.currentTarget.value))} onchange={(e) => set('glass', e.currentTarget.value)} /></label>
        <label class="range"><span>Размытие фона</span><b>{fxValue('blur')} px</b><input type="range" id="glass-blur" min="0" max="28" step="1" value={fxValue('blur')} oninput={(e) => preview('blur', Number(e.currentTarget.value))} onchange={(e) => set('blur', e.currentTarget.value)} /></label>
        <label class="range"><span>Насыщенность цвета</span><b>{fxValue('sat')}%</b><input type="range" id="glass-sat" min="100" max="200" step="5" value={fxValue('sat')} oninput={(e) => preview('sat', Number(e.currentTarget.value))} onchange={(e) => set('sat', e.currentTarget.value)} /></label>
        <label class="range"><span>Яркость бликов</span><b>{fxValue('sheen')}%</b><input type="range" id="sheen" min="0" max="100" step="5" value={fxValue('sheen')} oninput={(e) => preview('sheen', Number(e.currentTarget.value))} onchange={(e) => set('sheen', e.currentTarget.value)} /></label>
        <label class="range"><span>Грань стекла</span><b>{fxValue('rim')}%</b><input type="range" id="glass-rim" min="0" max="100" step="5" value={fxValue('rim')} oninput={(e) => preview('rim', Number(e.currentTarget.value))} onchange={(e) => set('rim', e.currentTarget.value)} /></label>
        <label class="range"><span>Глубина тени</span><b>{fxValue('shadow')}%</b><input type="range" id="glass-shadow" min="0" max="100" step="5" value={fxValue('shadow')} oninput={(e) => preview('shadow', Number(e.currentTarget.value))} onchange={(e) => set('shadow', e.currentTarget.value)} /></label>
        <p class="sublabel">Скорость переходов</p>
        <Choice id="speed" label="Скорость переходов" options={speeds} value={s.fx.speed} pick={(v) => set('speed', v)} />
        <button type="button" class="wide" id="glass-reset" onclick={resetGlass}>Сбросить настройки стекла</button>
        <p class="hint">Стекло — только в окнах самого браузера: открытую страницу сайта размыть нельзя.</p>
      {:else}
        <p class="hint">Выключено: меньше памяти и быстрее отклик.</p>
      {/if}
    </div>
    <div data-sec="memory" class="card" id="sleeping">
      <h3>Усыплять вкладки</h3>
      <Choice id="sleep-after" label="Через сколько усыплять вкладки" options={sleeps} value={s.sleepAfter} pick={(v) => set('sleep_after', v)} />
      <p id="sleep-note" class="hint">
        {#if s.sleepAfter === 'auto'}Неактивная засыпает через {s.sleepUsual[0]} мин, выгружается через {s.sleepUsual[1]}.
        {:else if s.sleepAfter === 'never'}Вкладки не усыпляются: памяти уходит больше всего.
        {:else}Засыпает через {s.sleepAfter} мин, выгружается ещё через столько же.{/if}
      </p>
      <p class="hint">Не спят: закреплённые, со звуком и отмеченные вручную.</p>
    </div>
    <div data-sec="memory" class="card">
      <label class="sw-row"><span>Запоминать место в видео</span><input type="checkbox" class="toggle" id="video-resume" checked={s.videoResume} onchange={(e) => set('video_resume', e.currentTarget.checked ? 'on' : 'off')} /></label>
      <p class="hint">После выгрузки или перезапуска видео откроется на том же месте, на паузе.</p>
    </div>
    <fieldset data-sec="view" class="card">
      <legend>Тема</legend>
      {#each themes as [value, text] (value)}
        <label class="radio-row"><input type="radio" name="theme" checked={s.theme === value} onchange={() => set('theme', value)} /><span>{text}</span></label>
      {/each}
    </fieldset>
    <fieldset data-sec="panels" class="card">
      <legend>Вкладки</legend>
      {#each places as [value, text] (value)}
        <label class="radio-row"><input type="radio" name="tabs" checked={s.tabsAt === value} onchange={() => set('tabs', value)} /><span>{text}</span></label>
      {/each}
    </fieldset>
    <fieldset data-sec="panels" class="card">
      <legend>Вид</legend>
      <label class="sw-row"><span>Адресная панель снизу</span><input type="checkbox" class="toggle" id="bar-bottom" checked={s.bar === 'bottom'} onchange={(e) => set('bar', e.currentTarget.checked ? 'bottom' : 'top')} /></label>
      <button class="wide" id="view-edit" onclick={() => send('viewEdit', { on: !s!.editView })}>{s.editView ? 'Закончить изменение' : 'Изменить вид…'}</button>
      {#if s.editView}<p class="hint">Тащите кнопки мышью. Крестик прячет, плюс возвращает.</p>{/if}
      <button class="wide" id="view-all" onclick={() => send('toolbar', { order: '' })}>Показать все кнопки</button>
      <button class="wide" id="view-reset" onclick={() => send('lookReset')}>Вернуть как было</button>
    </fieldset>
    <details id="buttons" data-sec="panels" class="card" open>
      <summary>Кнопки панели</summary>
      <p class="hint">Редко нужные уберите под «⋯».</p>
      {#each s.toolbar.filter(([id]) => id !== 'address' && id !== 'settings' && !s!.off.includes(id)) as [id, shown] (id)}
        <label class="tool">
          <Icon name={id} />
          <span>{toolNames[id]}</span>
          <select data-place={id} value={!shown ? 'hidden' : s.extra.includes(id) ? 'more' : 'bar'} onchange={(e) => send('toolPlace', { id, place: e.currentTarget.value })}>
            <option value="bar">На панели</option>
            <option value="more">Под «⋯»</option>
            <option value="hidden">Скрыта</option>
          </select>
        </label>
      {/each}
    </details>
    <fieldset data-sec="panels" class="card">
      <legend>Инструменты разработчика</legend>
      <select id="devtools-at" value={s.devtoolsAt} onchange={(e) => set('devtools', e.currentTarget.value)}>
        <option value="right">Справа от страницы</option>
        <option value="window">Отдельным окном</option>
      </select>
    </fieldset>
    <fieldset data-sec="panels" class="card">
      <legend>Поиск из адресной строки</legend>
      <select id="search-engine" value={s.search} onchange={(e) => set('search', e.currentTarget.value)}>
        {#each s.searches as [key, name] (key)}<option value={key}>{name}</option>{/each}
      </select>
      <label class="pick">Перевод выделенного текста (правая кнопка мыши)
        <select id="translate-to" value={s.translate} onchange={(e) => set('translate', e.currentTarget.value)}>
          <option value="both">На русский и украинский</option>
          <option value="ru">Только на русский</option>
          <option value="uk">Только на украинский</option>
          <option value="en">На английский</option>
        </select>
      </label>
    </fieldset>
    <fieldset data-sec="data" class="card">
      <legend>Папка загрузок</legend>
      <p class="path" id="download-dir">{s.downloadDir ?? ''}</p>
      <button class="wide" id="download-pick" onclick={() => send('pickDownloads')}>Выбрать папку…</button>
    </fieldset>
    {#if s.install}
    <fieldset data-sec="about" class="card">
      <legend>Программа на этом компьютере</legend>
      {#if !s.install.here}
        <p class="hint">Появится в меню «Пуск». Права администратора не нужны.</p>
        <button class="wide" id="install" onclick={() => send('install')}>{s.install.present ? 'Заменить установленную этой' : 'Установить на этот компьютер'}</button>
      {/if}
      {#if s.install.present}
        <button class="wide" id="default-app" onclick={() => send('defaultApp')}>Сделать браузером по умолчанию…</button>
        <p class="hint">Удалить: «Параметры Windows → Приложения». Данные сохранятся.</p>
      {/if}
      {#if s.install.status}<p id="install-status" class="hint">{s.install.status}</p>{/if}
    </fieldset>
    {/if}
    <fieldset data-sec="data" class="card">
      <legend>Синхронизация</legend>
      <p class="hint">Переносит избранное, настройки, пароли, историю и подписки.</p>
      {#if s.sync.dir}
        <p class="path">{s.sync.dir}</p>
        <button class="wide" id="sync-now" onclick={() => send('syncNow')}>Синхронизировать сейчас</button>
        {#if s.sync.key}
          <p class="hint">Ключ для второго компьютера. Не кладите его в ту же папку Диска.</p>
          <p class="code" id="sync-code">{s.sync.key}</p>
          <button class="wide" onclick={() => send('syncCopyKey')}>Копировать ключ</button>
        {:else}
          <button class="wide" id="sync-show" onclick={() => send('syncShowKey')}>Показать ключ</button>
        {/if}
        <button class="wide" id="sync-off" onclick={() => send('syncOff')}>Отключить</button>
        {#if s.sync.locked}<p class="hint">Пароли под мастер-паролем ({s.sync.locked}) не переносятся.</p>{/if}
      {:else}
        <p class="path" id="sync-dir">{folder ? `Папка: ${folder}` : 'Папка не выбрана'}</p>
        {#each s.sync.folders.filter((d) => d !== folder) as dir (dir)}
          <button class="wide path" onclick={() => (syncDir = dir)}>Взять {dir}</button>
        {/each}
        <button class="wide" id="sync-pick" onclick={() => send('syncPick', { dir: folder })}>Выбрать папку…</button>
        <button class="wide" id="sync-create" onclick={() => send('syncCreate', { dir: folder })}>Первый компьютер: создать ключ</button>
        <input id="sync-key" class="field-input" placeholder="Ключ с первого компьютера" bind:value={syncKey} autocomplete="off" spellcheck="false" />
        <button class="wide" id="sync-join" onclick={() => send('syncJoin', { dir: folder, key: syncKey })}>Второй компьютер: подключить</button>
      {/if}
      {#if s.sync.status}<p id="sync-status" class="hint">{s.sync.status}</p>{/if}
    </fieldset>
    <fieldset data-sec="guard" id="permissions" class="card">
      <legend>Разрешения сайтов</legend>
      {#if !s.permissions?.length}<p class="hint">Пока пусто: когда сайт спросит камеру, микрофон или место, вопрос появится сверху.</p>{/if}
      <ul>
        {#each s.permissions ?? [] as [kind, site, name, allowed] (`${kind} ${site}`)}
          <li>
            <span>{site.replace('https://', '').replace(/\/$/, '')}<small>{name}: {allowed ? 'разрешено' : 'запрещено'}</small></span>
            <button class="fill" title="В следующий раз сайт спросит снова" onclick={() => send('permForget', { kind, site })}>Забыть</button>
          </li>
        {/each}
      </ul>
    </fieldset>
    <fieldset data-sec="data" id="backup" class="card">
      <legend>Копия всех данных</legend>
      <p class="hint">Избранное, настройки и пароли — в один файл под вашим паролем.</p>
      <input id="bk-pass" class="field-input" type="password" placeholder="Пароль копии (от 8 знаков)" bind:value={copy} autocomplete="new-password" />
      <input id="bk-repeat" class="field-input" type="password" placeholder="Ещё раз, для новой копии" bind:value={again} autocomplete="new-password" />
      <button class="wide" id="bk-save" onclick={saveCopy}>Сохранить копию в «Загрузки»</button>
      <label class="sw-row"><span>Заменить мои названия и настройки теми, что в копии</span><input type="checkbox" class="toggle" id="bk-replace" bind:checked={replace} /></label>
      {#if replace}<p class="hint">Нынешние названия, папки, настройки и правила заменятся старыми, при синхронизации — и на других компьютерах.</p>{/if}
      <label class="file">Восстановить из копии…<input type="file" id="bk-file" accept=".mwb" onchange={loadCopy} /></label>
      <p class="hint">Чтобы восстановить, впишите пароль копии в первое поле и выберите файл. Добавится только то, чего у вас нет. История в копию не входит.</p>
      {#if differ || s.backup}<p id="bk-status" class="hint">{differ || s.backup}</p>{/if}
    </fieldset>
    <div data-sec="view" class="card">
      <label class="sw-row"><span>Заголовок окна Windows</span><input type="checkbox" class="toggle" id="frame" checked={s.frame === 'system'} onchange={(e) => set('frame', e.currentTarget.checked ? 'system' : 'tabs')} /></label>
    </div>
    <fieldset data-sec="guard" class="card">
      <legend>Блокировка на всех сайтах</legend>
      <p class="hint">Насколько строго убирать рекламу и слежку.</p>
      <select id="level" value={s.level} onchange={(e) => set('level', e.currentTarget.value)}>
        {#each levels as [value, text] (value)}<option {value}>{text}</option>{/each}
      </select>
    </fieldset>
    <div data-sec="guard" class="card">
      <label class="sw-row"><span>Не показывать Shorts на YouTube</span><input type="checkbox" class="toggle" id="no-shorts" checked={s.noShorts} onchange={(e) => set('no_shorts', e.currentTarget.checked ? 'on' : 'off')} /></label>
      <p class="hint">Шорты пропадают из лент, а ссылка на шорт ведёт на главную.</p>
    </div>
    <fieldset data-sec="guard" class="card">
      <legend>Списки фильтров</legend>
      {#each s.lists as l (l.id)}
        <label class="sw-row list">
          <span>{l.title}<small>{day(l.date)}</small></span>
          <input type="checkbox" class="toggle" name={l.id} checked={l.on} onchange={(e) => set(l.id, e.currentTarget.checked ? 'on' : 'off')} />
        </label>
      {/each}
      <div class="divider"></div>
      <label class="sw-row"><span>Обновлять самим</span><input type="checkbox" class="toggle" checked={s.autoUpdate} onchange={(e) => set('auto_update', e.currentTarget.checked ? 'on' : 'off')} /></label>
      <button class="wide" disabled={s.building} onclick={() => send('update')}>Обновить сейчас</button>
      {#if s.status}<p class="hint">{s.status}</p>{/if}
    </fieldset>
    <fieldset data-sec="guard" class="card">
      <legend>Свои правила</legend>
      <textarea rows="5" spellcheck="false" placeholder={'||реклама.пример^\n@@||разрешить.пример^'} value={typed ?? s.rules} oninput={(e) => (typed = e.currentTarget.value)}></textarea>
      <button class="wide" id="save-rules" onclick={saveRules}>Сохранить</button>
    </fieldset>
    <fieldset data-sec="memory" class="card">
      <legend>Модули</legend>
      {#each s.modules as [id, title, on] (id)}
        <label class="sw-row"><span>{title}</span><input type="checkbox" class="toggle" id="mod-{id}" checked={on} onchange={(e) => set(`mod_${id}`, e.currentTarget.checked ? 'on' : 'off')} /></label>
      {/each}
      <p class="hint">Выключенный не тратит память. Сохранённое остаётся.</p>
    </fieldset>
    {#if !s.off.includes('passwords')}
    <fieldset data-sec="pass" class="card">
      <legend>Пароли</legend>
      <label class="sw-row"><span>Подставлять самим, если запись одна</span><input type="checkbox" class="toggle" id="autofill" checked={s.autofill} onchange={(e) => set('autofill', e.currentTarget.checked ? 'on' : 'off')} /></label>
      <label class="sw-row"><span>Предлагать сохранить после входа</span><input type="checkbox" class="toggle" id="offer-save" checked={s.offerSave} onchange={(e) => set('offer_save', e.currentTarget.checked ? 'on' : 'off')} /></label>
    </fieldset>
    <button data-sec="pass" class="wide" id="open-passwords" onclick={() => send('panel', { kind: 'passwords' })}><Icon name="key" size={14} /> Пароли…</button>
    {/if}
    {#if s.journal}
      <button data-sec="about" class="wide" id="journal" title="Что ломалось: без адресов и паролей" onclick={() => send('journal')}>Открыть журнал ошибок…</button>
    {/if}
    <button data-sec="about" class="wide" title="Ctrl+P" onclick={print}><Icon name="print" size={14} /> Печать…</button>
    <button data-sec="guard" class="wide" id="clear-data" onclick={() => (clearing ? send('clearData') : null, (clearing = !clearing))}>{clearing ? 'Да: выйти из всех сайтов и очистить' : 'Очистить cookies и кэш…'}</button>
    {#if sought && !matched}<p id="settings-none">Ничего не нашлось.</p>{/if}
    </div>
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
      <label class="sw-row"><span>Пауза до перезапуска</span><input type="checkbox" class="toggle" id="pause" checked={s.paused} onchange={(e) => send('pause', { on: e.currentTarget.checked })} /></label>
      <p>Заблокировано на странице: {s.blocked}</p>
      <label class="sw-row"><span>Не усыплять этот сайт</span><input type="checkbox" class="toggle" id="awake" checked={s.awake} onchange={(e) => send('awake', { on: e.currentTarget.checked })} /></label>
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
  /* Верхняя строка панели с кнопками «шире» и «закрыть» стоит на месте, всё остальное уезжает под неё. */
  main:not(.left):not(.help):not(.overview):not(.palette) :global(h2:not(.sub)),
  .head {
    position: sticky;
    top: 0;
    z-index: 1;
    display: flex;
    align-items: center;
    height: 44px;
    margin: 0 -12px 8px;
    padding: 0 84px 0 12px;
    background: var(--surface);
  }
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
  /* Единый стиль полей ввода (в том числе #sync-key) */
  .field-input,
  #sync-key,
  #backup input[type='password'],
  form input,
  #pw-search {
    box-sizing: border-box;
    width: 100%;
    min-height: 34px;
    margin-top: 6px;
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    padding: 6px 10px;
    color: inherit;
    font: inherit;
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
  .change {
    display: flex;
    flex-direction: column;
    gap: 6px;
    width: 100%;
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
    display: flex;
    align-items: center;
    justify-content: center;
    box-sizing: border-box;
    width: 100%;
    min-height: 34px;
    margin-top: 6px;
    padding: 6px 10px;
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--surface);
    text-align: center;
    cursor: pointer;
  }
  .file:hover {
    background: var(--hover);
  }
  .file input {
    position: absolute;
    width: 1px;
    height: 1px;
    opacity: 0;
  }
  #buttons summary {
    cursor: pointer;
    padding: 2px 0 6px;
    font-weight: 600;
    font-size: 13px;
    list-style: none;
  }
  #buttons summary::-webkit-details-marker {
    display: none;
  }
  .tool {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 4px 0;
  }
  .tool span {
    flex: 1;
    min-width: 0;
  }
  /* Список выбора — по своему тексту, иначе он забирает всю строку и названия не видно. */
  .tool select {
    flex: none;
    width: auto;
    margin: 0;
  }
  #settings:not(.searching)[data-open=''] > :global([data-sec]:not([data-sec='home'])),
  #settings:not(.searching)[data-open='view'] > :global([data-sec]:not([data-sec='view'])),
  #settings:not(.searching)[data-open='panels'] > :global([data-sec]:not([data-sec='panels'])),
  #settings:not(.searching)[data-open='memory'] > :global([data-sec]:not([data-sec='memory'])),
  #settings:not(.searching)[data-open='guard'] > :global([data-sec]:not([data-sec='guard'])),
  #settings:not(.searching)[data-open='pass'] > :global([data-sec]:not([data-sec='pass'])),
  #settings:not(.searching)[data-open='data'] > :global([data-sec]:not([data-sec='data'])),
  #settings:not(.searching)[data-open='about'] > :global([data-sec]:not([data-sec='about'])),
  #settings.searching > :global([data-sec]:not(.hit)) {
    display: none;
  }
  #settings-back {
    display: flex;
    align-items: center;
    gap: 6px;
    height: 34px;
    padding: 0 14px 0 8px;
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--field);
    font-size: 14px;
    font-weight: 600;
  }
  #settings-find {
    box-sizing: border-box;
    width: 100%;
    height: 34px;
    margin-bottom: 10px;
    padding: 0 10px;
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--field);
    color: inherit;
    font: inherit;
  }
  nav button {
    display: flex;
    width: 100%;
    align-items: center;
    justify-content: space-between;
    margin-bottom: 6px;
    padding: 9px 10px 9px 12px;
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--field);
    text-align: left;
  }
  nav button:hover {
    background: var(--hover);
  }
  nav .chev {
    display: inline-flex;
    align-items: center;
    flex: none;
    padding-left: 8px;
    opacity: 0.7;
  }
  nav small {
    opacity: 0.68;
    margin-top: 2px;
  }

  /* Единая карточка для всех 8 экранов (заменяет разнобой fieldset / .box / details) */
  .card,
  fieldset.card,
  details.card {
    box-sizing: border-box;
    margin: 0 0 10px;
    padding: 12px;
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--field);
    min-width: 0;
  }
  .card legend {
    float: left;
    width: 100%;
    margin: 0 0 8px;
    padding: 0;
    font-size: 13px;
    font-weight: 600;
  }
  .card legend + :global(*) {
    clear: both;
  }
  .card h3 {
    margin: 0 0 8px;
    font-size: 13px;
    font-weight: 600;
  }
  .card p {
    margin: 6px 0;
  }
  .sublabel {
    display: block;
    margin: 8px 0 4px;
    font-size: 12px;
    opacity: 0.8;
  }
  .hint {
    font-size: 12px;
    line-height: 1.35;
    opacity: 0.72;
  }
  .divider {
    height: 1px;
    margin: 8px 0;
    background: var(--border);
    opacity: 0.65;
  }

  /* Адаптивная сетка кнопок времени усыпления (2 колонки на 264 px, в ряд на 396 px) */
  #sleeping {
    container-type: inline-size;
  }
  @container (max-width: 310px) {
    #sleeping :global(.choice) {
      display: grid;
      grid-template-columns: repeat(2, 1fr);
      gap: 4px;
    }
    #sleeping :global(.choice button:last-child) {
      grid-column: span 2;
    }
  }

  /* Переключатели «вкл/выкл» вместо мелких галочек */
  .sw-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    padding: 5px 0;
    cursor: pointer;
  }
  .sw-row > span {
    flex: 1;
    min-width: 0;
    line-height: 1.3;
  }
  input[type='checkbox'].toggle {
    appearance: none;
    -webkit-appearance: none;
    position: relative;
    flex: none;
    width: 38px;
    height: 22px;
    margin: 0;
    border: 1px solid var(--border);
    border-radius: 999px;
    background: var(--surface);
    cursor: pointer;
  }
  input[type='checkbox'].toggle::before {
    content: '';
    position: absolute;
    top: 2px;
    left: 2px;
    width: 16px;
    height: 16px;
    border-radius: 999px;
    background: currentColor;
    opacity: 0.65;
  }
  input[type='checkbox'].toggle:checked {
    background: var(--text);
    border-color: var(--text);
  }
  input[type='checkbox'].toggle:checked::before {
    transform: translateX(16px);
    background: var(--surface);
    opacity: 1;
  }
  :global(:root[data-style='arch']) input[type='checkbox'].toggle,
  :global(:root[data-style='arch']) input[type='checkbox'].toggle::before {
    border-radius: 2px;
  }
  :global(:root[data-effects='on']) input[type='checkbox'].toggle {
    transition: background-color 160ms cubic-bezier(0.16, 1, 0.3, 1), border-color 160ms cubic-bezier(0.16, 1, 0.3, 1);
  }
  :global(:root[data-effects='on']) input[type='checkbox'].toggle::before {
    transition: transform 160ms cubic-bezier(0.16, 1, 0.3, 1), background-color 160ms cubic-bezier(0.16, 1, 0.3, 1);
  }

  .radio-row {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 5px 0;
    cursor: pointer;
  }
  .radio-row input[type='radio'] {
    width: 16px;
    height: 16px;
    margin: 0;
    flex: none;
  }

  .range {
    display: flex;
    flex-wrap: wrap;
    justify-content: space-between;
    align-items: center;
    gap: 4px;
    padding: 4px 0;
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
  label {
    display: flex;
    gap: 6px;
    padding: 3px 0;
  }
  small {
    display: block;
    opacity: 0.65;
  }
  select,
  textarea,
  #filter {
    box-sizing: border-box;
    width: 100%;
    min-height: 34px;
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    padding: 6px 8px;
    color: inherit;
    font: inherit;
  }
  textarea {
    resize: vertical;
    user-select: text;
  }
  /* Перенос длинных подписей внутри 264 px без обрезания */
  .wide {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
    box-sizing: border-box;
    width: 100%;
    min-height: 34px;
    height: auto;
    margin-top: 6px;
    padding: 6px 10px;
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--surface);
    line-height: 1.25;
    white-space: normal;
    text-align: center;
  }
  .wide:hover {
    background: var(--hover);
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
    padding: 4px 0;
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
    padding: 0 8px;
    border: 1px solid var(--border);
    border-radius: var(--radius);
  }
  .scale-block {
    margin: 4px 0 6px;
  }
  .scale-head {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: 8px;
  }
  .scale-block #ui-scale {
    display: flex;
    gap: 2px;
    padding: 2px;
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--surface);
  }
  .scale-block #ui-scale button {
    flex: 1 0 auto;
    height: 28px;
    padding: 0 4px;
    border-radius: max(2px, calc(var(--radius) - 2px));
    white-space: nowrap;
  }
  .scale-block #ui-scale button[aria-pressed='true'] {
    background: var(--text);
    color: var(--surface);
  }
  .scale-locked #ui-scale {
    opacity: 0.5;
  }
  .scale-locked #ui-scale button {
    cursor: not-allowed;
  }
</style>
