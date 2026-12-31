<script lang="ts">
  import { send } from './host'
  import Icon from './Icon.svelte'

  type Section = { id: string; title: string; items?: string[]; keys?: [string, string][] }
  // Текст приходит из программы только вместе с открытой справкой (crates/shell/src/help.json).
  let { sections }: { sections: Section[] } = $props()

  let body: HTMLElement
  const show = (id: string) => body.querySelector(`#help-${id}`)?.scrollIntoView()
  const focus = (node: HTMLElement) => node.focus()
</script>

<header>
  <h1>Справка</h1>
  <button id="help-close" title="Закрыть справку (Esc)" onclick={() => send('panel')}><Icon name="close" size={14} /> Закрыть</button>
</header>
<div class="help">
  <nav>
    {#each sections as s (s.id)}
      <button onclick={() => show(s.id)}>{s.title}</button>
    {/each}
  </nav>
  <!-- Фокус нужен, чтобы листать клавишами. -->
  <article bind:this={body} tabindex="-1" use:focus>
    {#each sections as s (s.id)}
      <section id="help-{s.id}">
        <h2>{s.title}</h2>
        {#each s.items ?? [] as text}<p>{text}</p>{/each}
        {#if s.keys}
          <dl>
            {#each s.keys as [key, what]}<dt>{key}</dt><dd>{what}</dd>{/each}
          </dl>
        {/if}
      </section>
    {/each}
  </article>
</div>

<style>
  header {
    display: flex;
    justify-content: space-between;
    align-items: center;
    padding: 12px 0;
  }
  h1 {
    margin: 0;
    font-size: 20px;
  }
  header button {
    height: 34px;
    padding: 0 12px;
    border: 1px solid var(--border);
  }
  .help {
    display: flex;
    flex: 1;
    gap: 16px;
    min-height: 0;
  }
  nav {
    display: flex;
    flex-direction: column;
    flex: none;
    width: 200px;
    overflow: auto;
  }
  nav button {
    flex: none;
    padding: 6px 8px;
    text-align: left;
  }
  article {
    flex: 1;
    overflow: auto;
    outline: none;
    user-select: text;
    line-height: 1.5;
  }
  section {
    max-width: 640px;
    padding-bottom: 8px;
  }
  h2 {
    margin: 8px 0;
    font-size: 16px;
  }
  p {
    margin: 0 0 8px;
  }
  dl {
    display: grid;
    grid-template-columns: max-content 1fr;
    gap: 4px 16px;
    margin: 0;
  }
  dt {
    font-weight: 600;
  }
  dd {
    margin: 0;
  }
  @media (max-width: 520px) {
    nav {
      display: none;
    }
  }
</style>
