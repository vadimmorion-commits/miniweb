<script lang="ts">
  import { host, send } from './host'

  // Поле нового имени группы. Появляется по «Переименовать» и двойному щелчку по кнопке группы.
  let { groups }: { groups: [number, string][] } = $props()

  let editing: number | null = $state(null)
  let name = $state('')
  let number = $derived(groups.findIndex((g) => g[0] === editing) + 1)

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

  function focus(node: HTMLInputElement) {
    node.focus()
    node.select()
  }

  $effect(() => {
    const listen = (e: MessageEvent) => {
      const found = groups.find((g) => g[0] === e.data.renameGroup)
      if (!found) return
      name = found[1]
      editing = found[0]
    }
    host.addEventListener('message', listen)
    return () => host.removeEventListener('message', listen)
  })
</script>

{#if editing !== null}
  <label class="group-name">
    Имя группы {number}:
    <input bind:value={name} onkeydown={key} onblur={() => done(true)} use:focus maxlength="30" spellcheck="false" />
  </label>
{/if}

<style>
  .group-name {
    display: flex;
    flex: none;
    align-items: center;
    gap: 6px;
    white-space: nowrap;
  }
  input {
    width: 130px;
    height: 24px;
    padding: 0 8px;
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--field);
    user-select: text;
  }
</style>
