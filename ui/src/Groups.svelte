<script lang="ts">
  import { send } from './host'
  import Icon from './Icon.svelte'

  // Кнопки групп: только номера, все одного размера — переключение ничего не сдвигает. Имя в подсказке.
  // Что внутри чужой группы, здесь не видно и не хранится.
  let { groups, current, compact = false, drop = null }: { groups: [number, string][]; current: number; compact?: boolean; drop?: string | null } = $props()

  const LIMIT = 9

  function menu(e: MouseEvent, id: number) {
    e.preventDefault()
    send('group', { action: 'menu', id })
  }
</script>

<div class="groups" class:compact>
  {#each groups as [id, title], i (id)}
    <button class="chip pick" class:current={id === current} class:drop={drop === String(id)} data-group={id} title={`${title} (Ctrl+${i + 1}). Правая кнопка: переименовать или удалить`} aria-pressed={id === current} onclick={() => send('group', { action: 'switch', id })} ondblclick={() => send('group', { action: 'ask', id })} oncontextmenu={(e) => menu(e, id)}>{i + 1}</button>
  {/each}
  {#if groups.length < LIMIT}
    <button class="chip add" class:drop={drop === 'new'} data-group="new" title="Новая группа вкладок" onclick={() => send('group', { action: 'add' })}><Icon name="groupAdd" /></button>
  {/if}
</div>

<style>
  .groups {
    display: flex;
    flex: none;
    align-items: center;
    gap: 3px;
    app-region: no-drag;
    margin-right: 4px;
  }
  .chip {
    box-sizing: border-box;
    flex: none;
    width: 24px;
    min-width: 24px;
    height: 24px;
    padding: 0;
    border: 1px solid var(--border);
    border-radius: 50%;
    line-height: 20px;
    text-align: center;
  }
  .groups .chip.current {
    background: var(--text);
    border-color: var(--text);
    color: var(--surface);
  }
  .add {
    border-color: transparent;
  }
  .groups .chip.drop {
    outline: 2px solid var(--warning);
    background: var(--hover);
    color: var(--text);
  }
  .compact {
    flex-direction: column;
    margin: 0 0 4px;
  }
</style>
