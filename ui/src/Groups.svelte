<script lang="ts">
  import { host, send } from './host'

  // Метки групп: только имена. Что внутри чужой группы, здесь не видно и не хранится.
  let { groups, current, compact = false, drop = null }: { groups: [number, string][]; current: number; compact?: boolean; drop?: string | null } = $props()

  const LIMIT = 9
  let editing: number | null = $state(null)
  let name = $state('')

  function rename(id: number) {
    const found = groups.find((g) => g[0] === id)
    if (!found) return
    // Клавиатура могла уйти странице: без неё поле не напечатает.
    send('group', { action: 'edit', id })
    name = found[1]
    editing = id
  }

  function done(save: boolean) {
    if (editing === null) return
    if (save) send('group', { action: 'rename', id: editing, name })
    editing = null
  }

  function key(e: KeyboardEvent) {
    if (e.key !== 'Enter' && e.key !== 'Escape') return
    e.preventDefault()
    e.stopPropagation()
    done(e.key === 'Enter')
  }

  function menu(e: MouseEvent, id: number) {
    e.preventDefault()
    send('group', { action: 'menu', id })
  }

  function focus(node: HTMLInputElement) {
    node.focus()
    node.select()
  }

  $effect(() => {
    const listen = (e: MessageEvent) => e.data.renameGroup !== undefined && rename(e.data.renameGroup)
    host.addEventListener('message', listen)
    return () => host.removeEventListener('message', listen)
  })
</script>

<div class="groups" class:compact>
  {#each groups as [id, title], i (id)}
    <span class="chip" class:current={id === current} class:drop={drop === String(id)} data-group={id}>
      {#if editing === id}
        <input bind:value={name} onkeydown={key} onblur={() => done(true)} use:focus maxlength="30" spellcheck="false" />
      {:else}
        <button class="pick" title={`Группа «${title}» (Ctrl+Shift+${i + 1}). Правая кнопка: переименовать или удалить`} onclick={() => send('group', { action: 'switch', id })} ondblclick={() => rename(id)} oncontextmenu={(e) => menu(e, id)}>{compact ? i + 1 : title}</button>
        {#if id === current && !compact}<button class="more" title="Переименовать или удалить группу" onclick={(e) => menu(e, id)}>▾</button>{/if}
      {/if}
    </span>
  {/each}
  {#if groups.length < LIMIT}
    <button class="add" class:drop={drop === 'new'} data-group="new" title="Новая группа вкладок" onclick={() => send('group', { action: 'add' })}>{compact || groups.length > 1 ? '⊞' : '⊞ группа'}</button>
  {/if}
</div>

<style>
  .groups {
    display: flex;
    flex: 0 1 auto;
    flex-wrap: nowrap;
    align-items: center;
    gap: 3px;
    min-width: 0;
    app-region: no-drag;
    margin-right: 4px;
  }
  .chip {
    display: flex;
    flex: 0 1 auto;
    min-width: 24px;
    height: 24px;
    border: 1px solid var(--border);
    border-radius: 12px;
    overflow: hidden;
  }
  .chip.current {
    background: var(--surface);
    border-color: var(--text);
  }
  button {
    border-radius: 0;
    white-space: nowrap;
  }
  .pick {
    min-width: 0;
    max-width: 120px;
    padding: 0 8px;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .more {
    flex: none;
    padding: 0 5px 0 2px;
  }
  .add {
    flex: none;
    height: 24px;
    padding: 0 6px;
    border-radius: 12px;
  }
  input {
    width: 110px;
    min-width: 0;
    border: 0;
    padding: 0 8px;
    background: var(--field);
  }
  .drop {
    outline: 2px solid var(--warning);
    outline-offset: -2px;
    background: var(--hover);
  }
  .compact {
    flex: none;
    flex-direction: column;
    margin: 0 0 4px;
  }
  .compact .chip {
    width: 28px;
  }
  .compact .pick {
    flex: 1;
    padding: 0;
  }
  .compact input {
    width: 28px;
    padding: 0;
  }
</style>
