<script lang="ts">
  import { windowDrag } from './windrag'
  import { toolNames } from './tools'
  import { flip } from 'svelte/animate'
  import { host, send } from './host'
  import Dial from './Dial.svelte'
  import Split from './Split.svelte'
  import Groups from './Groups.svelte'
  import GroupName from './GroupName.svelte'
  import Sound from './Sound.svelte'
  import Icon from './Icon.svelte'
  import { look } from './look.svelte'

  type Tab = { id: number; title: string; url: string; icon: string; state: 'live' | 'sleeping' | 'unloaded'; loading: boolean; private: boolean; split: boolean; sound: 'playing' | 'muted' | null; pinned: boolean }
  type State = {
    tabs: Tab[]
    active: number
    back: boolean
    forward: boolean
    zoom: number
    blocked: number
    protected: boolean | null
    notice: string
    tabsAt: 'top' | 'left' | 'right' | 'hidden'
    theme: 'system' | 'light' | 'dark'
    panel: 'settings' | 'blocker' | 'tabs' | 'passwords' | 'overview' | null
    keys: number
    offer: { site: string; username: string; update: boolean } | null
    ask: { id: number; site: string; what: string } | null
    update?: { found: string | null; ready: boolean } | null
    bookmarked: boolean
    frame: 'tabs' | 'system'
    maximized: boolean
    tabsWidth: number
    off: string[]
    bar: 'top' | 'bottom'
    toolbar: [string, boolean][]
    editView: boolean
    extra: string[]
    pinned: boolean
    dialLayout: string
    dial: { url: string; title: string; icon: string }[] | null
    groups: [number, string][]
    group: number
    inspecting?: boolean
    video?: boolean
    pip?: boolean
    narrow?: boolean
    touch?: boolean
    scale?: number
    subsFresh?: number
    panelWidth?: number
    split: { stacked: boolean; panes: { id: number; x: number; y: number; w: number; h: number; loaded: boolean }[] } | null
  }

  let s: State = $state({ tabs: [], keys: 0, bookmarked: false, offer: null, ask: null, active: 0, back: false, forward: false, zoom: 100, blocked: 0, protected: null, notice: '', frame: 'tabs', maximized: false, tabsWidth: 44, tabsAt: 'top', theme: 'system', panel: null, off: [], bar: 'top', toolbar: [], editView: false, extra: [], pinned: false, dialLayout: 'grid', dial: null, groups: [], group: 1, split: null })

  let tab = $derived(s.tabs.find((t) => t.id === s.active))
  // На вопрос сайта отвечают не сразу: иначе второй щелчок двойного разрешил бы то, чего не прочли.
  let asked = $derived(s.ask?.id ?? 0)
  let ripe = $state(0)
  $effect(() => {
    const id = asked
    const timer = setTimeout(() => (ripe = id), 600)
    return () => clearTimeout(timer)
  })
  let typed: string | null = $state(null)
  let input: HTMLInputElement

  // Значки приходят по одному разу, дальше по метке.
  let icon: Record<string, string> = $state({})

  host.addEventListener('message', (e: MessageEvent) => {
    // Предложения для быстрого доступа разбирает он сам.
    if (e.data.suggest || e.data.renameGroup !== undefined) return
    Object.assign(icon, e.data.icons)
    if (e.data.focusAddress) {
      input.focus()
      input.select()
      return
    }
    if (e.data.active !== s.active) typed = null
    // Пока вкладку несут, обновление не должно вернуть её на старое место.
    const at = carried ? s.tabs.findIndex((t) => t.id === carried!.id) : -1
    s = e.data
    if (at >= 0) {
      const from = s.tabs.findIndex((t) => t.id === carried!.id)
      if (from >= 0) s.tabs.splice(at, 0, ...s.tabs.splice(from, 1))
    }
    for (const key in icon) if (!s.tabs.some((t) => t.icon === key) && !s.dial?.some((t) => t.icon === key)) delete icon[key]
  })
  send('ready')

  // Rust ставит страницу в свободное место: сообщаем, сколько занято с каждой стороны.
  let hole: HTMLDivElement
  function report() {
    const r = hole.getBoundingClientRect()
    send('insets', { sides: [r.left, r.top, innerWidth - r.right, innerHeight - r.bottom], scale: devicePixelRatio })
  }
  $effect(() => {
    const observer = new ResizeObserver(report)
    observer.observe(hole)
    matchMedia(`(resolution: ${devicePixelRatio}dppx)`).addEventListener('change', report)
    return () => observer.disconnect()
  })
  // Узкое окно, как телефон: сверху имя сайта, снизу адрес и пять кнопок. «Изменить вид» — только в обычном.
  let narrow = $derived(!!s.narrow && !s.editView)
  let more = $state(false)
  const MAIN = ['back', 'reload', 'address', 'shield', 'overview', 'bookmarks', 'settings']
  let rest = $derived(tools.filter(([id]) => !MAIN.includes(id)))
  let site = $derived.by(() => {
    try {
      return new URL(tab!.url).host || label(tab!)
    } catch {
      return tab ? label(tab) : ''
    }
  })
  let shownTool = (id: string) => tools.some(([t]) => t === id)

  // Узкое окно: не поместившиеся кнопки уходят на скрытые строки панели, «⋯» перечисляет их списком.
  let spilled = $state(false)
  // Вопрос браузера или сообщение нельзя прятать: тогда панель раскрывается сама.
  let urgent = $state(false)
  let barWidth = $state(0)
  let bar: HTMLDivElement | undefined = $state()

  $effect(() => {
    void [s, barWidth]
    if (!bar) return
    const below = (css: string) => [...bar!.querySelectorAll<HTMLElement>(css)].some((e) => !e.closest('.window, .extras') && e.offsetTop > 30)
    spilled = below('button:not(.spill), form')
    urgent = below('.offer, .ask, .notice, .fresh')
  })

  // Боковые вкладки: значки или ширина, выбранная мышью.
  const ICONS = 44
  let dragged: number | null = $state(null)
  let width = $derived(dragged ?? s.tabsWidth)
  let icons = $derived((s.tabsAt === 'left' || s.tabsAt === 'right') && width <= ICONS)
  const fit = (w: number) => (w < 90 ? ICONS : Math.min(400, Math.max(120, Math.round(w))))

  function grab(e: PointerEvent) {
    ;(e.currentTarget as HTMLElement).setPointerCapture(e.pointerId)
    dragged = s.tabsWidth
  }

  function pull(e: PointerEvent) {
    if (dragged === null) return
    const side = s.panel && !over.includes(s.panel) ? (s.panelWidth ?? 264) : 0
    dragged = fit(s.tabsAt === 'left' ? e.clientX : innerWidth - e.clientX - side)
  }

  function drop() {
    if (dragged === null) return
    s.tabsWidth = dragged
    send('set', { key: 'tabs_width', value: String(dragged) })
    dragged = null
  }

  // Эти панели лежат поверх страницы и места не занимают.
  const over = ['tabs', 'search', 'overview']

  const toggle = () => send('set', { key: 'tabs_width', value: String(s.tabsWidth > ICONS ? ICONS : 220) })

  // Панели могут сдвинуть место, не меняя его размера (вкладки слева и справа). Строка, а не само состояние:
  // оно приходит целиком, и отчёт на каждое замыкал бы круг с программой.
  let arranged = $derived(`${s.tabsAt} ${s.panel} ${s.bar} ${narrow} ${s.touch} ${s.scale} ${more} ${open}`)
  $effect(() => {
    void arranged
    report()
  })

  function go(e: SubmitEvent) {
    e.preventDefault()
    send('navigate', { text: typed ?? tab?.url ?? '' })
    typed = null
    input.blur()
  }

  // Скрытые вкладки открываются мышью у левого края. Где край накрыт самой панелью, окно этого не видит.
  function nearEdge(e: PointerEvent) {
    if (s.tabsAt !== 'hidden' || narrow || e.buttons || e.clientX >= 3) return
    const box = hole.getBoundingClientRect()
    if (e.clientY >= box.top && e.clientY < box.bottom) send('edge')
  }

  function escape(e: KeyboardEvent) {
    if (e.key === 'Escape' && s.panel) send('panel')
  }

  function keydown(e: KeyboardEvent) {
    if (e.key === 'Escape') {
      typed = null
      input.blur()
      send('focusPage')
    }
  }

  const label = (t: Tab) => t.title || t.url || 'Новая вкладка'

  // Перетаскивание вкладок: копия едет под мышью, остальные расступаются. Программе уходит итог.
  type Carry = { id: number; pinned: boolean; pointer: number; x: number; y: number; dx: number; dy: number; box: DOMRect; area: DOMRect; strip: HTMLElement }
  let grabbed: Carry | null = null
  // Что сейчас несут и где оно нарисовано.
  let carried: { id: number; left: number; top: number; width: number; height: number } | null = $state(null)
  let ghost = $derived(s.tabs.find((t) => t.id === carried?.id))
  // Метка группы, над которой несут вкладку: отпустить — значит перенести туда.
  let onto: string | null = $state(null)

  function take(e: PointerEvent, id: number) {
    if (e.button !== 0) return
    const tab = (e.currentTarget as HTMLElement).parentElement!
    const strip = tab.parentElement!
    const box = tab.getBoundingClientRect()
    grabbed = { id, pinned: tab.classList.contains('pinned'), pointer: e.pointerId, x: e.clientX, y: e.clientY, dx: e.clientX - box.left, dy: e.clientY - box.top, box, area: strip.getBoundingClientRect(), strip }
  }

  function shift(e: PointerEvent) {
    const g = grabbed
    if (!g || e.pointerId !== g.pointer) return
    // Отпускание кнопки потерялось: кладём, чтобы вкладка не прилипла к указателю.
    if (e.buttons === 0) return put()
    if (!carried) {
      if (Math.hypot(e.clientX - g.x, e.clientY - g.y) < 6) return
      // Держим за саму полосу: вкладка в списке переезжает, и захват на ней бы слетел.
      try {
        g.strip.setPointerCapture(g.pointer)
      } catch {}
    }
    // Копия не уходит за пределы полосы: выше и ниже уже страница.
    const fit = (v: number, from: number, to: number) => Math.min(Math.max(v, from), Math.max(from, to))
    const row = s.tabsAt === 'top'
    // Закреплённые в широкой колонке стоят рядком: их несут в обе стороны.
    const free = g.pinned && !row && !icons
    const left = row || free ? fit(e.clientX - g.dx, g.area.left, g.area.right - g.box.width) : g.box.left
    const top = row ? g.box.top : fit(e.clientY - g.dy, g.area.top, g.area.bottom - g.box.height)
    carried = { id: g.id, left, top, width: g.box.width, height: g.box.height }
    const chip = document.elementsFromPoint(e.clientX, e.clientY).map((n) => (n as HTMLElement).dataset?.group).find((id) => id !== undefined)
    onto = chip !== undefined && chip !== String(s.group) ? chip : null
    if (onto !== null) return
    const from = s.tabs.findIndex((t) => t.id === g.id)
    if (from < 0) return
    let to = from
    if (free) {
      // Рядком: место той закреплённой, что под указателем.
      const under = document.elementsFromPoint(e.clientX, e.clientY).map((n) => (n as HTMLElement).closest<HTMLElement>('.tab.pinned:not(.carried)')).find(Boolean)
      if (under) to = s.tabs.findIndex((t) => t.id === +under.dataset.tab!)
    } else {
      // Место меняется, когда копия прошла середину соседа. Соседи — только своего вида.
      const centre = row ? left + g.box.width / 2 : top + g.box.height / 2
      const places = [...g.strip.querySelectorAll<HTMLElement>('[data-tab]')].map((n) => (row ? n.offsetLeft + n.offsetWidth / 2 : n.offsetTop - g.strip.scrollTop + n.offsetHeight / 2))
      const same = (i: number) => !!s.tabs[i]?.pinned === g.pinned
      while (to > 0 && same(to - 1) && centre < places[to - 1]) to--
      while (to < places.length - 1 && same(to + 1) && centre > places[to + 1]) to++
    }
    if (to >= 0 && to !== from) s.tabs.splice(to, 0, ...s.tabs.splice(from, 1))
  }

  function put() {
    if (carried && onto !== null) send('tabAction', { id: carried.id, action: `group:${onto}` })
    else if (carried) send('moveTab', { id: carried.id, to: s.tabs.findIndex((t) => t.id === carried!.id) })
    onto = null
    grabbed = null
    carried = null
  }

  function menu(e: MouseEvent, id: number) {
    e.preventDefault()
    send('tabMenu', { id })
  }

  let open = $derived(dots && urgent)

  // Что сейчас перечислено в списке «⋯»: выбранный там пункт — это нажатие на саму спрятанную кнопку.
  let listed: HTMLButtonElement[] = []

  // Значок кнопки — как он нарисован в панели, только непрозрачность точек: цвет программа берёт из темы.
  async function mask(svg: SVGSVGElement | null, size: number): Promise<number[]> {
    if (!svg) return []
    const copy = svg.cloneNode(true) as SVGSVGElement
    const from = [svg, ...svg.querySelectorAll('*')]
    const to = [copy, ...copy.querySelectorAll('*')]
    // Толщину и заливку значкам задают стили страницы: в отдельной картинке их нужно вписать в сам рисунок.
    from.forEach((node, i) => {
      const style = getComputedStyle(node)
      for (const key of ['fill', 'stroke', 'stroke-width', 'stroke-linecap', 'stroke-linejoin', 'stroke-dasharray', 'opacity', 'fill-opacity', 'stroke-opacity']) (to[i] as SVGElement).style.setProperty(key, style.getPropertyValue(key))
    })
    copy.setAttribute('xmlns', 'http://www.w3.org/2000/svg')
    copy.setAttribute('width', String(size))
    copy.setAttribute('height', String(size))
    const image = new Image()
    image.src = `data:image/svg+xml;charset=utf-8,${encodeURIComponent(new XMLSerializer().serializeToString(copy))}`
    try {
      await image.decode()
    } catch {
      return []
    }
    const canvas = document.createElement('canvas')
    canvas.width = canvas.height = size
    const paint = canvas.getContext('2d')!
    paint.drawImage(image, 0, 0, size, size)
    return [...paint.getImageData(0, 0, size, size).data].filter((_, i) => i % 4 === 3)
  }

  async function showMore(e: MouseEvent) {
    const box = (e.currentTarget as HTMLElement).getBoundingClientRect()
    // Значок рисуется сразу нужного размера: растянутый получился бы мутным.
    const size = Math.round((s.touch ? 20 : s.scale === 125 ? 19 : s.scale === 115 ? 18 : 16) * devicePixelRatio)
    listed = [...bar!.querySelectorAll<HTMLButtonElement>('button:not(.spill)')].filter((b) => b.offsetTop > 30 && !b.closest('.window, .offer'))
    const items = await Promise.all(listed.map(async (b) => {
      const id = b.closest<HTMLElement>('[data-item]')?.dataset.item
      const name = (id && toolNames[id]) || b.title.split(/[(:]/)[0].trim()
      return { title: id === 'shield' ? `${name} (${b.textContent!.trim()})` : name, off: b.disabled, on: b.classList.contains('pressed'), icon: await mask(b.querySelector('svg'), size) }
    }))
    send('moreMenu', { items, size, x: box.right, y: box.bottom, w: box.width, h: box.height })
  }

  $effect(() => {
    const pick = (e: Event) => listed[(e as CustomEvent).detail - 1]?.click()
    addEventListener('morepick', pick)
    return () => removeEventListener('morepick', pick)
  })

  // «Изменить вид»: кнопки тащат мышью, щелчок прячет или возвращает.
  let moving: { id: string; x: number; moved: boolean; list: [string, boolean][] } | null = $state(null)
  // Кнопки выключенных модулей не показываются вовсе.
  let tools = $derived((moving?.list ?? s.toolbar).filter(([id, shown]) => (shown || s.editView) && !s.off.includes(id)))
  // Редко нужные лежат под «⋯»; в «Изменить вид» и в узком виде они стоят вместе со всеми.
  let extra = $derived(s.editView || narrow ? [] : tools.filter(([id]) => s.extra.includes(id)))
  let main = $derived(extra.length ? tools.filter((t) => !extra.includes(t)) : tools)
  // «⋯» нужна, когда что-то не поместилось или что-то убрано под неё.
  let dots = $derived((spilled || extra.length > 0) && !s.editView)
  const write = (list: [string, boolean][]) => send('toolbar', { order: list.map(([id, shown]) => (shown ? id : `-${id}`)).join(',') })

  function lift(e: PointerEvent, id: string) {
    moving = { id, x: e.clientX, moved: false, list: s.toolbar.map((t) => [...t] as [string, boolean]) }
    ;(e.currentTarget as HTMLElement).setPointerCapture(e.pointerId)
  }

  function carry(e: PointerEvent) {
    if (!moving || (!moving.moved && Math.abs(e.clientX - moving.x) < 6)) return
    moving.moved = true
    const over = document.elementsFromPoint(e.clientX, e.clientY).map((n) => (n as HTMLElement).dataset?.tool).find((id) => id && id !== moving!.id)
    if (!over) return
    const list = moving.list
    const from = list.findIndex((t) => t[0] === moving!.id)
    const to = list.findIndex((t) => t[0] === over)
    // Переносим, только пройдя середину соседа: иначе широкая адресная строка заставляет кнопки прыгать.
    const box = document.querySelector(`[data-tool="${over}"]`)!.getBoundingClientRect()
    if (from < to ? e.clientX < box.left + box.width / 2 : e.clientX > box.left + box.width / 2) return
    list.splice(to, 0, ...list.splice(from, 1))
  }

  function release() {
    if (!moving) return
    const { id, moved, list } = moving
    moving = null
    if (!moved) return
    s.toolbar = list
    write(list)
  }

  function toggleTool(id: string) {
    const list = s.toolbar.map(([t, shown]) => [t, t === id ? !shown : shown] as [string, boolean])
    s.toolbar = list
    write(list)
  }
</script>

<svelte:window onkeydown={escape} onpointermove={(e) => (shift(e), nearEdge(e))} onpointerup={put} onpointercancel={put} />

{#snippet windowButtons()}
  <!-- Пустое место тянет окно, двойной щелчок разворачивает. -->
  <div class="drag"></div>
  <div class="window">
    <button title="Свернуть" onclick={() => send('window', { action: 'min' })}><Icon name="winMin" size={14} /></button>
    <button title={s.maximized ? 'Восстановить' : 'Развернуть'} onclick={() => send('window', { action: 'max' })}><Icon name={s.maximized ? 'winRestore' : 'winMax'} size={14} /></button>
    <button class="close" title="Закрыть" onclick={() => send('window', { action: 'close' })}><Icon name="close" size={14} /></button>
  </div>
{/snippet}

{#snippet newTabs()}
  <button class="new" title="Новая вкладка (Ctrl+T)" onclick={() => send('new')}><Icon name="plus" /></button>
  <button class="new incognito-new" title="Новая приватная вкладка: без истории и паролей (Ctrl+Shift+N)" onclick={() => send('newPrivate')}><Icon name="incognito" /></button>
{/snippet}

{#snippet tabStrip()}
<div class="tabs" class:column={s.tabsAt !== 'top'} class:icons style:width={s.tabsAt === 'top' ? null : `${width}px`}>
  <Groups groups={s.groups} current={s.group} compact={icons} drop={onto} />
  {#each s.tabs as t (t.id)}
    <div class="tab" role="tab" tabindex="-1" data-tab={t.id} class:active={t.id === s.active} class:idle={t.state !== 'live'} class:carried={t.id === carried?.id} class:private={t.private} class:parted={t.split} class:pinned={t.pinned} animate:flip={{ duration: 140 }} oncontextmenu={(e) => menu(e, t.id)}>
      <button class="name" title={`${t.private ? 'Приватная: ' : ''}${t.pinned ? 'Закреплена: ' : ''}${label(t)}${t.split ? ' (в параллельном просмотре)' : ''}${t.pinned ? '. Правая кнопка: открепить' : ''}`} onclick={() => send('activate', { id: t.id })} onauxclick={(e) => e.button === 1 && send('close', { id: t.id })} onpointerdown={(e) => take(e, t.id)}>
        {#if t.private}<i class="mask"><Icon name="incognito" size={14} /></i>{/if}
        {#if t.loading}<span class="dot">…</span>{:else if icon[t.icon]}<img src={icon[t.icon]} alt="" draggable="false" />{:else if icons || t.pinned}<b>{label(t)[0].toUpperCase()}</b>{/if}
        <span>{label(t)}</span>
      </button>
      {#if t.sound}<Sound id={t.id} state={t.sound} />{/if}
      {#if !t.pinned}<button class="x" title="Закрыть (Ctrl+W)" onclick={() => send('close', { id: t.id })}><Icon name="close" size={12} /></button>{/if}
    </div>
  {/each}
  {@render newTabs()}
  {#if s.frame === 'tabs' && s.tabsAt === 'top'}{@render windowButtons()}{/if}
</div>
{/snippet}

{#snippet grip()}
  <!-- Край колонки: тянуть, двойной щелчок сворачивает в значки и обратно. -->
  <div class="grip" role="separator" title="Ширина вкладок" onpointerdown={grab} onpointermove={pull} onpointerup={drop} onlostpointercapture={drop} ondblclick={toggle}></div>
{/snippet}

{#if carried && ghost}
  <div class="ghost" class:icons={icons || ghost.pinned} class:private={ghost.private} style:left={`${carried.left}px`} style:top={`${carried.top}px`} style:width={`${carried.width}px`} style:height={`${carried.height}px`}>
    {#if icon[ghost.icon]}<img src={icon[ghost.icon]} alt="" draggable="false" />{:else if icons || ghost.pinned}<b>{label(ghost)[0].toUpperCase()}</b>{/if}
    {#if !icons && !ghost.pinned}<span>{label(ghost)}</span>{/if}
  </div>
{/if}

{#if !narrow && s.tabsAt === 'top'}{@render tabStrip()}{/if}

{#snippet tool(id: string)}
  {#if id === 'back'}
    <button title="Назад (Alt+←)" disabled={!s.back} onclick={() => send('back')}><Icon name="back" /></button>
  {:else if id === 'forward'}
    <button title="Вперёд (Alt+→)" disabled={!s.forward} onclick={() => send('forward')}><Icon name="forward" /></button>
  {:else if id === 'reload'}
    {#if tab?.loading}
      <button title="Остановить" onclick={() => send('stop')}><Icon name="close" /></button>
    {:else}
      <button title="Обновить (F5)" onclick={() => send('reload')}><Icon name="reload" /></button>
    {/if}
  {:else if id === 'hard'}
    <button class="hard" title="Обновить начисто: взять всё для этой страницы заново, мимо кэша; вход на сайт останется (Ctrl+F5)" disabled={!tab?.url && !s.editView} onclick={() => send('hardReload')}><Icon name="hard" /></button>
  {:else if id === 'address'}
    <form onsubmit={go} class:private={tab?.private}>
      {#if tab?.private}<span class="incognito" title="История, вкладка и пароли после закрытия не сохраняются"><Icon name="incognito" size={14} /> Приватная</span>{/if}
      <input
        bind:this={input}
        value={typed ?? tab?.url ?? ''}
        oninput={(e) => (typed = e.currentTarget.value)}
        onfocus={(e) => e.currentTarget.select()}
        onkeydown={keydown}
        placeholder={tab?.private ? 'Приватная вкладка: история и пароли не сохраняются' : 'Адрес или поиск'}
        spellcheck="false"
      />
    </form>
    <!-- Только когда на странице есть видео; поверх самой страницы ничего не рисуется. -->
    {#if s.video && !s.editView}
      <button class="pip" class:pressed={s.pip} aria-pressed={!!s.pip} title={s.pip ? 'Видео в маленьком окне: нажмите, чтобы вернуть на страницу' : 'Картинка в картинке: видео в маленьком окне поверх других программ'} onclick={() => send('pip')}>
        <Icon name="pip" size={18} />
      </button>
    {/if}
  {:else if id === 'star'}
    <button class="star" title="В избранное (Ctrl+D)" onclick={() => send('bookmark')}><Icon name={s.bookmarked ? 'starOn' : 'star'} /></button>
  {:else if id === 'pin'}
    <button class="pin" class:pressed={s.pinned} disabled={!tab?.url && !s.editView} title={s.pinned ? 'Убрать из быстрого доступа' : 'Добавить сайт в быстрый доступ (плитки на новой вкладке)'} onclick={() => send('pin')}><Icon name="pin" /></button>
  {:else if id === 'shield'}
    {#if s.protected !== null || s.editView}
      <button class="shield" class:off={!s.protected} class:pressed={s.panel === 'blocker'} title="Блокировщик: уровень для сайта и журнал" onclick={() => send('panel', { kind: 'blocker' })}>
        <Icon name={s.protected ? 'shield' : 'shieldOff'} /> {s.protected ? s.blocked : 'выкл'}
      </button>
    {/if}
  {:else if id === 'search'}
    <button title="Поиск везде (Ctrl+K)" class="find" class:pressed={s.panel === 'search'} onclick={() => send('panel', { kind: 'search' })}><Icon name="search" /></button>
  {:else if id === 'overview'}
    <button title="Обзор вкладок плитками (Ctrl+Shift+E)" class="overview" class:pressed={s.panel === 'overview'} onclick={() => send('panel', { kind: 'overview' })}><Icon name="overview" /></button>
  {:else if id === 'split'}
    <button title="Параллельный просмотр: 2–4 вкладки на одном экране" class="parallel" class:pressed={!!s.split} onclick={() => send('split', { action: 'menu' })}><Icon name="split" /></button>
  {:else if id === 'bookmarks'}
    <button title="Избранное (Ctrl+Shift+O)" class="library" class:pressed={s.panel === 'bookmarks'} onclick={() => send('panel', { kind: 'bookmarks' })}><Icon name="bookmarks" /></button>
  {:else if id === 'history'}
    <button title="История (Ctrl+H)" class="past" class:pressed={s.panel === 'history'} onclick={() => send('panel', { kind: 'history' })}><Icon name="history" /></button>
  {:else if id === 'subs'}
    <button title={s.subsFresh ? `Подписки: новых ${s.subsFresh}` : 'Подписки'} class="subs" class:pressed={s.panel === 'subs'} onclick={() => send('panel', { kind: 'subs' })}><Icon name="subs" />{#if s.subsFresh}<sup>{s.subsFresh > 99 ? '99+' : s.subsFresh}</sup>{/if}</button>
  {:else if id === 'downloads'}
    <button title="Загрузки (Ctrl+J)" class="loads" class:pressed={s.panel === 'downloads'} onclick={() => send('panel', { kind: 'downloads' })}><Icon name="downloads" /></button>
  {:else if id === 'devtools'}
    <button title="Инструменты разработчика (F12)" class="inspect" class:pressed={s.inspecting} disabled={!tab?.url && !s.editView} onclick={() => send('devtools')}><Icon name="devtools" /></button>
  {:else if id === 'settings'}
    <button title="Настройки (Ctrl+,)" class="gear" class:pressed={s.panel === 'settings'} onclick={() => send('panel', { kind: 'settings' })}><Icon name="settings" /></button>
  {/if}
{/snippet}

{#snippet asides()}
  {#if s.notice}<span class="notice">{s.notice}</span>{/if}
  {#if s.offer}
    <span class="offer" title={`${s.offer.username || 'без имени'} на ${s.offer.site}`}>
      <span>{s.offer.update ? 'Обновить пароль' : 'Сохранить пароль'} {s.offer.username} на {s.offer.site}?</span>
      <button class="yes" onclick={() => send('offer', { answer: 'save' })}>Да</button>
      <button class="never" title="Больше не спрашивать на этом сайте" onclick={() => send('offer', { answer: 'never' })}>Никогда</button>
      <button class="later" title="Не сейчас" onclick={() => send('offer', { answer: 'later' })}><Icon name="close" size={14} /></button>
    </span>
  {/if}
  {#if (s.update?.found || s.update?.ready) && s.panel !== 'settings'}
    <button class="fresh" title="Подробности в настройках" onclick={() => send('panel', { kind: 'settings' })}><Icon name="up" size={14} /> Обновление</button>
  {/if}
  {#if s.ask}
    <span class="offer ask" title={`Сайт ${s.ask.site} хочет ${s.ask.what}`}>
      <!-- У длинного имени важен конец: начало мог подобрать сам сайт (`bank.com.….evil.test`). -->
      <span><b>{s.ask.site.length > 40 ? '…' + s.ask.site.slice(-40) : s.ask.site}</b> хочет {s.ask.what}</span>
      <button class="yes" disabled={ripe !== s.ask.id} onclick={() => send('permit', { id: s.ask!.id, answer: 'allow' })}>Разрешить</button>
      <button class="never" title="Запретить и запомнить" disabled={ripe !== s.ask.id} onclick={() => send('permit', { id: s.ask!.id, answer: 'deny' })}>Запретить</button>
      <button class="later" title="Не сейчас" onclick={() => send('permit', { id: s.ask!.id, answer: 'later' })}><Icon name="close" size={14} /></button>
    </span>
  {/if}
  {#if s.zoom !== 100}
    <button title="Вернуть 100% (Ctrl+0)" onclick={() => send('zoomReset')}>{s.zoom}%</button>
  {/if}
  {#if s.keys > 0 || s.panel === 'passwords'}
    <button class="keys" class:pressed={s.panel === 'passwords'} title="Пароли для этого сайта (Ctrl+Shift+L заполняет)" onclick={() => send('panel', { kind: 'passwords' })}><Icon name="key" /> {s.keys}</button>
  {/if}
{/snippet}

{#snippet toolbar()}
<div class="bar" class:bottom={s.bar === 'bottom'} class:editing={s.editView} class:open={open || s.editView} class:framed={s.frame === 'tabs' && s.tabsAt !== 'top' && s.bar === 'top'} class:spilled={dots} use:windowDrag bind:this={bar} bind:clientWidth={barWidth}>
  <!-- Кнопки групп — в самом начале: тогда их место не зависит от того, что правее. -->
  {#if s.tabsAt === 'hidden'}<Groups groups={s.groups} current={s.group} />{/if}
  <GroupName groups={s.groups} />
  {#each main as [id, shown] (id)}
    <div class="item" data-item={id} class:wide={id === 'address'} class:hidden={!shown} class:extra={s.editView && s.extra.includes(id)}>
      {@render tool(id)}
      {#if s.editView}
        <!-- Накладка: в этом режиме кнопка не нажимается, а перетаскивается. -->
        <div class="handle" data-tool={id} role="button" tabindex="-1" title={`${toolNames[id]}: перетащите на другое место`} onpointerdown={(e) => lift(e, id)} onpointermove={carry} onpointerup={release} onlostpointercapture={release}></div>
        {#if id !== 'address' && id !== 'settings'}
          <button class="badge" data-badge={id} title={`${shown ? 'Спрятать' : 'Вернуть'}: ${toolNames[id]}`} onclick={() => toggleTool(id)}><Icon name={shown ? 'close' : 'plus'} size={10} /></button>
        {/if}
      {/if}
    </div>
  {/each}
  {#if s.tabsAt === 'hidden'}
    <button class="count" class:pressed={s.panel === 'tabs'} title="Вкладки (Ctrl+Shift+A)" onclick={() => send('panel', { kind: 'tabs' })}><Icon name="list" /> {s.tabs.length}</button>
    {@render newTabs()}
  {/if}
  {@render asides()}
  {#if dots}<button class="spill" title="Дополнительные кнопки" aria-haspopup="menu" onclick={showMore}><Icon name="more" size={18} /></button>{/if}
  {#if s.editView}<span class="notice">Изменение вида</span><button class="done" onclick={() => send('viewEdit', { on: false })}>Готово</button>{/if}
  {#if s.frame === 'tabs' && s.tabsAt !== 'top' && s.bar === 'top'}{@render windowButtons()}{/if}
  {#if extra.length}
    <!-- Эти всегда спрятаны: по пункту списка «⋯» нажимается сама кнопка. -->
    <div class="extras">
      {#each extra as [id] (id)}<div class="item" data-item={id}>{@render tool(id)}</div>{/each}
    </div>
  {/if}
</div>
{/snippet}

{#snippet phoneTop()}
  <div class="phonetop" class:private={tab?.private}>
    <button class="chip" title="Группы и список вкладок" class:pressed={s.panel === 'tabs'} onclick={() => send('panel', { kind: 'tabs' })}>{s.groups.findIndex((g) => g[0] === s.group) + 1 || 1}</button>
    <span class="site">{#if tab?.private}<Icon name="incognito" size={14} /> {/if}{site}</span>
    {#if shownTool('reload')}{@render tool('reload')}{/if}
    {#if s.frame === 'tabs'}{@render windowButtons()}{/if}
  </div>
{/snippet}

{#snippet phoneBar()}
  <div class="bar phone">
    <GroupName groups={s.groups} />
    <div class="asides">{@render asides()}</div>
    {#if more}
      <!-- Остальные кнопки обычной панели: в узком виде ничего не пропадает. -->
      <div class="more" role="menu" tabindex="-1" onclick={() => (more = false)} onkeydown={() => {}}>
        {#each rest as [id] (id)}<div class="item">{@render tool(id)}</div>{/each}
        <button class="incognito-new" title="Новая приватная вкладка (Ctrl+Shift+N)" onclick={() => send('newPrivate')}><Icon name="incognito" /></button>
        <button class="groupnew" title="Новая группа вкладок" onclick={() => send('group', { action: 'add' })}><Icon name="groupAdd" /></button>
      </div>
    {/if}
    <div class="line">
      {#if shownTool('address')}<div class="item wide">{@render tool('address')}</div>{/if}
      {#if shownTool('shield')}<div class="item">{@render tool('shield')}</div>{/if}
    </div>
    <nav>
      {@render tool('back')}
      <button class="overview" title="Обзор вкладок" class:pressed={s.panel === 'overview'} onclick={() => send('panel', { kind: 'overview' })}><Icon name="overview" size={18} /> {s.tabs.length}</button>
      <button class="new" title="Новая вкладка (Ctrl+T)" onclick={() => send('new')}><Icon name="plus" size={20} /></button>
      <button class="library" title="Избранное (Ctrl+Shift+O)" class:pressed={s.panel === 'bookmarks'} onclick={() => send('panel', { kind: 'bookmarks' })}><Icon name="bookmarks" size={18} /></button>
      {@render tool('settings')}
      <button class="others" title="Ещё кнопки" class:pressed={more} aria-expanded={more} onclick={() => (more = !more)}><Icon name="more" size={18} /></button>
    </nav>
  </div>
{/snippet}

{#if narrow}{@render phoneTop()}{/if}

<!-- Панель снизу: наверху остаётся полоска с кнопками окна. -->
{#if !narrow && s.frame === 'tabs' && s.tabsAt !== 'top' && s.bar === 'bottom'}<div class="tabs caption">{@render windowButtons()}</div>{/if}

{#if !narrow && s.bar === 'top'}{@render toolbar()}{/if}

<div class="middle">
  {#if !narrow && s.tabsAt === 'left'}{@render tabStrip()}{@render grip()}{/if}
  <div class="page" class:edge={!narrow && s.tabsAt === 'hidden'} bind:this={hole}>
    {#if s.split}
      <Split split={s.split} tabs={s.tabs} active={s.active} icons={icon} dial={s.dial} layout={s.dialLayout} />
    {:else if s.dial}
      {#key s.active}<Dial tiles={s.dial} icons={icon} incognito={!!tab?.private} layout={s.dialLayout} />{/key}
    {/if}
  </div>
  {#if !narrow && s.tabsAt === 'right'}{@render grip()}{@render tabStrip()}{/if}
  {#if !narrow && s.panel && !over.includes(s.panel)}<div class="side" style:width={`${s.panelWidth ?? 264}px`}></div>{/if}
</div>

{#if narrow}{@render phoneBar()}{:else if s.bar === 'bottom'}{@render toolbar()}{/if}

<style>
  :global(body) {
    display: flex;
    flex-direction: column;
  }
  .tabs {
    display: flex;
    flex: none;
    gap: 2px;
    padding: 4px 0 0 6px;
    height: 30px;
  }
  .tab,
  .new,
  .window {
    app-region: no-drag;
  }
  .tabs:not(.column) {
    app-region: drag;
  }
  .drag {
    flex: 1;
    min-width: 40px;
    align-self: stretch;
    app-region: drag;
  }
  .window {
    display: flex;
    flex: none;
    align-self: stretch;
  }
  .window button {
    width: 44px;
    height: auto;
    border-radius: 0;
  }
  .window .close:hover {
    background: #c42b1c;
    color: #fff;
  }
  .column .window,
  .column .drag {
    display: none;
  }
  .tab {
    position: relative;
    display: flex;
    flex: 0 1 220px;
    min-width: 0;
    /* Узость вкладки меряется по ней самой: значку звука решать, где встать. */
    container-type: inline-size;
    border-radius: var(--radius) var(--radius) 0 0;
  }
  .tab.active {
    background: var(--surface);
  }
  .tab.private :global(.sound) {
    color: #fff;
  }
  @container (max-width: 110px) {
    .tab :global(.sound) {
      position: absolute;
      right: 0;
      bottom: 0;
      width: 16px;
      height: 16px;
      border: 1px solid var(--border);
      border-radius: 50%;
      background: var(--field);
    }
    .tab :global(.sound svg) {
      width: 10px;
      height: 10px;
    }
    .tab.private :global(.sound) {
      background: #5b3a8e;
    }
  }
  /* Вкладки, которые сейчас делят экран. */
  .tab.parted {
    box-shadow: inset 0 2px 0 var(--warning);
  }
  /* Приватную видно сразу в любой теме: свой цвет и значок. */
  .tab.private,
  .ghost.private,
  .incognito {
    background: #5b3a8e;
    color: #fff;
  }
  .tab.private.active {
    background: #7a4fc0;
  }
  .mask {
    flex: none;
    font-style: normal;
  }
  .icons .tab.private .name img,
  .icons .tab.private .name b {
    display: none;
  }
  .incognito {
    align-self: center;
    flex: none;
    margin-right: 4px;
    padding: 2px 8px;
    border-radius: 10px;
    white-space: nowrap;
  }
  form.private input {
    border: 2px solid #7a4fc0;
  }
  /* На месте несомой вкладки остаётся пустое гнездо, сама она едет под мышью. */
  .tab.carried {
    visibility: hidden;
  }
  .ghost {
    position: fixed;
    z-index: 5;
    box-sizing: border-box;
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 0 8px;
    pointer-events: none;
    background: var(--field);
    border: 1px solid var(--text);
    border-radius: var(--radius);
    box-shadow: 0 2px 10px #0008;
  }
  .ghost.icons {
    justify-content: center;
    padding: 0;
  }
  .ghost span {
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  :global(body:has(.ghost)),
  :global(body:has(.ghost) *) {
    cursor: grabbing !important;
  }
  /* Закреплённые: только значок, без крестика, перед остальными и отделены чертой. */
  .tab.pinned {
    flex: 0 0 36px;
  }
  .tab.pinned .name {
    justify-content: center;
    padding: 0;
  }
  .tab.pinned .name > span:not(.dot) {
    display: none;
  }
  .tab.pinned + .tab:not(.pinned),
  .tab.pinned + .new {
    position: relative;
    margin-left: 9px;
  }
  .tab.pinned + .tab:not(.pinned)::before,
  .tab.pinned + .new::before {
    content: '';
    position: absolute;
    top: 5px;
    bottom: 5px;
    left: -6px;
    border-left: 1px solid var(--border);
  }
  .column .tab.pinned + .tab:not(.pinned),
  .column .tab.pinned + .new {
    margin: 9px 0 0;
  }
  .column .tab.pinned + .tab:not(.pinned)::before,
  .column .tab.pinned + .new::before {
    top: -6px;
    right: 4px;
    bottom: auto;
    left: 4px;
    border-left: 0;
    border-top: 1px solid var(--border);
  }
  .column:not(.icons) .tab.pinned {
    width: 34px;
  }
  .tabs.column {
    flex-flow: row wrap;
    align-content: flex-start;
    box-sizing: border-box;
    height: auto;
    padding: 6px;
    overflow: hidden auto;
    scrollbar-width: thin;
  }
  .column :global(.groups) {
    width: 100%;
  }
  .column :global(.groups:not(.compact)) {
    flex: none;
    flex-wrap: wrap;
    margin: 0 0 4px;
  }
  .column .tab {
    flex: none;
    width: 100%;
    height: 30px;
    border-radius: var(--radius);
  }
  .column .new {
    width: 100%;
    height: 30px;
    flex: none;
  }
  .grip {
    flex: none;
    width: 4px;
    cursor: col-resize;
    touch-action: none;
    background: var(--surface);
  }
  .grip:hover,
  .grip:active {
    background: var(--border);
  }
  /* Только значки: название в подсказке, крестик в углу при наведении. */
  .icons .name {
    justify-content: center;
    padding: 0;
  }
  .icons .name span:not(.dot) {
    display: none;
  }
  .icons .x {
    display: none;
    position: absolute;
    top: 0;
    right: 0;
    width: 14px;
    height: 14px;
    margin: 0;
    padding: 0;
    line-height: 12px;
    border-radius: 7px;
    background: var(--border);
  }
  .icons .tab:hover .x {
    display: block;
  }
  .icons .x:hover {
    background: #c42b1c;
    color: #fff;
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
  .tabs,
  .bar {
    --private: #7a4fc0;
  }
  /* Тем же цветом, что и приватные вкладки: понятно, что это за кнопка. */
  .incognito-new {
    border-bottom: 2px solid var(--private);
  }
  .bar {
    display: flex;
    flex: none;
    height: 38px;
    align-items: center;
    gap: 4px;
    padding: 0 0 0 6px;
    background: var(--surface);
  }
  /* Свободное место достаётся адресу. Окно тащат за любой просвет панели: кнопки и поля не в счёт. */
  .bar {
    app-region: drag;
  }
  .bar :global(:is(button, input, select, form, label, [role='button'], [role='menu'])) {
    app-region: no-drag;
  }
  .bar .drag {
    flex: none;
    min-width: 8px;
  }
  /* Всё, что не влезло в первую строку, ждёт ниже; кнопки окна и «»» всегда на месте. */
  .bar:not(.phone) {
    position: relative;
    box-sizing: border-box;
    flex-wrap: wrap;
    align-content: flex-start;
    row-gap: 8px;
    overflow: hidden;
    /* Поле сверху и снизу зависит от высоты панели: её меняют стиль, масштаб и режим «под палец». */
    padding-block: var(--bar-pad, 4px);
  }
  .bar:not(.phone).open {
    height: auto;
  }
  .bar:not(.phone) > :global(*),
  .bar:not(.phone) .item > :global(*) {
    flex-shrink: 0;
    white-space: nowrap;
  }
  .bar:not(.phone) .item > :global(form) {
    flex: 1 1 220px;
    min-width: 0;
  }
  .bar.framed {
    padding-right: 140px;
  }
  .bar.spilled {
    padding-right: 42px;
  }
  .bar.framed.spilled {
    padding-right: 174px;
  }
  .bar.framed .drag {
    display: none;
  }
  .bar.framed .window {
    position: absolute;
    top: 0;
    right: 0;
    height: 100%;
  }
  /* Кнопки окна — во всю высоту панели, а не как остальные: иначе прилипают к верху. */
  .bar.framed .window button {
    height: auto;
  }
  .spill {
    position: absolute;
    top: var(--bar-pad, 4px);
    right: 6px;
  }
  .bar.framed .spill {
    right: 138px;
  }
  .bar .subs sup {
    margin-left: 2px;
    font-size: 11px;
    font-weight: 600;
    color: var(--warning);
  }
  .bar button {
    min-width: 30px;
    height: 30px;
  }
  form {
    flex: 1;
    display: flex;
  }
  form input {
    flex: 1;
    height: 26px;
    border: 1px solid var(--border);
    border-radius: 13px;
    padding: 0 12px;
    font: inherit;
    background: var(--field);
    color: inherit;
  }
  .notice {
    color: var(--warning);
    white-space: nowrap;
  }
  .offer {
    display: flex;
    flex: none;
    align-items: center;
    gap: 2px;
    padding-left: 8px;
    border: 1px solid var(--border);
    border-radius: var(--radius);
  }
  .offer > span {
    max-width: 360px;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .fresh {
    flex: none;
    padding: 0 10px;
    border: 1px solid var(--warning);
  }
  /* Вопрос сайта должен бросаться в глаза. */
  .ask {
    border: 2px solid var(--warning);
  }
  .ask .yes,
  .ask .never {
    padding: 0 8px;
    border: 1px solid var(--border);
  }
  .ask > span {
    max-width: 420px;
  }
  .item {
    display: contents;
  }
  .bar .extras {
    display: flex;
    flex-basis: 100%;
    flex-wrap: wrap;
    gap: 4px;
    min-width: 0;
    white-space: nowrap;
    visibility: hidden;
  }
  .editing .item.extra {
    outline: 2px dotted var(--warning);
  }
  .editing .item {
    display: flex;
    position: relative;
    outline: 1px dashed var(--border);
    border-radius: 6px;
  }
  /* Адрес и кнопка видео делят одно место в ряду. */
  .bar .pip {
    display: flex;
    flex: none;
    align-items: center;
    justify-content: center;
  }
  .editing .item.wide {
    flex: 1;
  }
  .item.hidden > :global(:not(.badge)) {
    opacity: 0.35;
  }
  .editing .item:not(.wide) {
    margin-right: 6px;
  }
  .bar .item .badge {
    position: absolute;
    top: -3px;
    right: -7px;
    z-index: 1;
    min-width: 15px;
    width: 15px;
    height: 15px;
    padding: 0;
    line-height: 13px;
    border-radius: 8px;
    background: var(--text);
    color: var(--surface);
    cursor: pointer;
  }
  .handle {
    position: absolute;
    inset: 0;
    cursor: grab;
    touch-action: none;
  }
  .done {
    flex: none;
    padding: 0 10px;
    border: 1px solid var(--border);
  }
  .caption {
    justify-content: flex-end;
  }
  .shield.off {
    color: var(--danger);
  }
  .middle {
    display: flex;
    flex: 1;
    min-height: 0;
  }
  .page {
    position: relative;
    flex: 1;
    min-width: 0;
    background: var(--surface);
  }
  /* Скрытые вкладки: у края остаётся полоска, за которой следит окно. */
  .page.edge {
    margin-left: 3px;
  }
  /* Узкий вид. */
  .phonetop {
    display: flex;
    flex: none;
    align-items: center;
    gap: 6px;
    height: 48px;
    padding-left: 8px;
    app-region: drag;
  }
  .phonetop.private {
    background: #5b3a8e;
    color: #fff;
  }
  .phonetop :global(button) {
    min-width: 40px;
    height: 40px;
    app-region: no-drag;
  }
  .phonetop .chip {
    border: 1px solid var(--border);
    border-radius: 50%;
  }
  .phonetop .site {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-align: center;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .phonetop .window {
    height: 48px;
  }
  .phonetop .window :global(button) {
    min-width: 0;
    width: 40px;
    height: 48px;
  }
  .phonetop .drag {
    display: none;
  }
  .bar.phone {
    flex-direction: column;
    align-items: stretch;
    height: auto;
    gap: 6px;
    padding: 6px 8px 8px;
    border-top: 1px solid var(--border);
  }
  .phone .asides {
    display: flex;
    flex-wrap: wrap;
    justify-content: center;
    gap: 4px;
  }
  .phone .asides:empty {
    display: none;
  }
  .phone .asides :global(.offer) {
    flex-wrap: wrap;
    white-space: normal;
  }
  .phone .line,
  .phone .more {
    display: flex;
    gap: 6px;
  }
  .phone .more {
    flex-wrap: wrap;
    justify-content: center;
  }
  .phone .line .item.wide {
    flex: 1;
    min-width: 0;
  }
  .bar.phone :global(button) {
    min-width: 44px;
    height: 44px;
  }
  .bar.phone form input {
    height: 40px;
    min-width: 0;
    border-radius: 20px;
  }
  .phone nav {
    display: grid;
    grid-template-columns: repeat(6, 1fr);
    justify-items: center;
    gap: 4px;
  }
  /* Место под боковую панель: сама она — отдельный WebView поверх. */
  .side {
    width: 264px;
    flex: none;
  }
</style>
