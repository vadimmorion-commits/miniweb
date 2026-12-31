<script lang="ts">
  import { send } from './host'
  import Dial from './Dial.svelte'
  import Icon from './Icon.svelte'

  // Параллельный просмотр. Сами страницы — отдельные окна поверх панели: ей достаются рамки, заголовки частей,
  // границы между ними и то, что видно в части без страницы. Места считает программа.
  type Tab = { id: number; title: string; url: string; icon: string; private: boolean }
  type Pane = { id: number; x: number; y: number; w: number; h: number; loaded: boolean }
  type Props = { split: { stacked: boolean; panes: Pane[] }; tabs: Tab[]; active: number; icons: Record<string, string>; dial: { url: string; title: string; icon: string }[] | null; layout: string }
  let { split, tabs, active, icons, dial, layout }: Props = $props()

  const label = (t?: Tab) => t?.title || t?.url || 'Новая вкладка'
  const find = (id: number) => tabs.find((t) => t.id === id)

  // Границы: у ряда — между соседними частями, у сетки — одна по ширине и одна по высоте.
  let lines = $derived.by(() => {
    const p = split.panes
    if (p.length === 4) return [{ index: 0, down: true, at: p[0].w }, { index: 1, down: false, at: p[0].h }]
    return p.slice(0, -1).map((c, index) => ({ index, down: !split.stacked, at: split.stacked ? c.y + c.h : c.x + c.w }))
  })

  let held: number | null = $state(null)
  let area: HTMLDivElement

  function grab(e: PointerEvent, index: number) {
    if (e.button !== 0) return
    held = index
    // Без захвата мышь, ушедшая на страницу (другое окно), потерялась бы.
    try {
      ;(e.currentTarget as HTMLElement).setPointerCapture(e.pointerId)
    } catch {}
  }

  function pull(e: PointerEvent, down: boolean) {
    if (held === null) return
    const box = area.getBoundingClientRect()
    const to = down ? (e.clientX - box.left) / box.width : (e.clientY - box.top) / box.height
    send('split', { action: 'cut', index: held, to: to * 1000 })
  }

  const activate = (id: number) => send('activate', { id })
</script>

<div class="parts" bind:this={area}>
  {#each split.panes as p (p.id)}
    {@const t = find(p.id)}
    <section class="pane" class:focused={p.id === active} class:private={t?.private} data-pane={p.id} style:left={`${p.x}px`} style:top={`${p.y}px`} style:width={`${p.w}px`} style:height={`${p.h}px`}>
      <header>
        <button class="title" title={t?.url || label(t)} onclick={() => activate(p.id)}>
          {#if t?.private}<i><Icon name="incognito" size={14} /></i>{:else if t && icons[t.icon]}<img src={icons[t.icon]} alt="" draggable="false" />{/if}
          <span>{label(t)}</span>
        </button>
        {#if split.panes.length < 4}
          <button class="turn" title={split.stacked ? 'Расположить рядом' : 'Расположить друг под другом'} onclick={() => { activate(p.id); send('split', { action: 'stack', on: !split.stacked }) }}><Icon name={split.stacked ? 'split' : 'stack'} size={14} /> {split.stacked ? 'Рядом' : 'Друг под другом'}</button>
        {/if}
        <button class="leave" title="Убрать из параллельного просмотра (вкладка останется)" onclick={() => send('split', { action: 'remove', id: p.id })}><Icon name="close" size={14} /></button>
      </header>
      <div class="body">
        {#if !t?.url}
          {#if p.id === active && dial}
            <Dial tiles={dial} {icons} incognito={!!t?.private} {layout} />
          {:else}
            <button class="empty" onclick={() => activate(p.id)}>Пустая часть. Нажмите, чтобы выбрать сайт</button>
          {/if}
        {:else if !p.loaded}
          <button class="empty" onclick={() => activate(p.id)}>Страница не загружена. Нажмите</button>
        {/if}
      </div>
    </section>
  {/each}
  {#each lines as l (l.index)}
    <div class="line" class:down={l.down} class:held={held === l.index} role="separator" title="Тяните, чтобы изменить размер" data-line={l.index} style:left={l.down ? `${l.at - 3}px` : '0'} style:top={l.down ? '0' : `${l.at - 3}px`} onpointerdown={(e) => grab(e, l.index)} onpointermove={(e) => pull(e, l.down)} onpointerup={() => (held = null)} onlostpointercapture={() => (held = null)}></div>
  {/each}
</div>

<style>
  .parts {
    position: absolute;
    inset: 0;
  }
  /* Поля 3 px и заголовок 24 px — те же, что в crates/shell/src/split.rs. */
  .pane {
    position: absolute;
    box-sizing: border-box;
    display: flex;
    flex-direction: column;
    border: 3px solid var(--border);
    background: var(--surface);
    overflow: hidden;
  }
  .pane.focused {
    border-color: var(--warning);
  }
  header {
    display: flex;
    flex: none;
    height: 24px;
    background: var(--frame);
  }
  .focused header {
    background: var(--field);
  }
  .private header {
    background: #5b3a8e;
    color: #fff;
  }
  header button {
    border-radius: 0;
    white-space: nowrap;
  }
  .title {
    display: flex;
    flex: 1;
    min-width: 0;
    align-items: center;
    gap: 6px;
    padding: 0 8px;
  }
  .title span {
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .focused .title span {
    font-weight: 600;
  }
  img {
    width: 16px;
    height: 16px;
  }
  i {
    font-style: normal;
  }
  .turn {
    flex: none;
    padding: 0 8px;
    overflow: hidden;
  }
  .leave {
    flex: none;
    width: 28px;
  }
  .leave:hover {
    background: #c42b1c;
    color: #fff;
  }
  .body {
    position: relative;
    flex: 1;
    min-height: 0;
  }
  .empty {
    position: absolute;
    inset: 0;
    width: 100%;
  }
  .line {
    position: absolute;
    height: 6px;
    width: 100%;
    cursor: row-resize;
    touch-action: none;
  }
  .line.down {
    width: 6px;
    height: 100%;
    cursor: col-resize;
  }
  .line:hover,
  .line.held {
    background: var(--text);
  }
</style>
