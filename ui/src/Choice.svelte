<script lang="ts">
  // Выбор одного из нескольких: все варианты на виду, нажатый залит.
  let { id, label, options, value, pick }: { id: string; label: string; options: readonly (readonly [string, string])[]; value: string; pick: (value: string) => void } = $props()
</script>

<div class="choice" {id} role="group" aria-label={label}>
  {#each options as [key, text] (key)}
    <button type="button" data-choice={key} aria-pressed={key === value} onclick={() => pick(key)}>{text}</button>
  {/each}
</div>

<style>
  .choice {
    display: flex;
    flex: none;
    flex-wrap: wrap;
    gap: 2px;
    padding: 2px;
    border: 1px solid var(--border);
    border-radius: var(--radius);
  }
  button {
    flex: 1 0 auto;
    height: 28px;
    padding: 0 4px;
    white-space: nowrap;
  }
  .choice button[aria-pressed='true'] {
    background: var(--text);
    color: var(--surface);
  }
</style>
