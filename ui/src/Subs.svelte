<script lang="ts">
  import { send } from './host'

  type Channel = { id: string; title: string; kids: boolean; videos: { id: string; title: string; date: string; fresh: boolean }[] }
  let { subs }: { subs: { channels: Channel[]; status: string; busy: boolean; kidsReady: boolean } } = $props()

  let shown = $state<Record<string, boolean>>({})
  let password = $state('')
  let fresh = $derived(subs.channels.reduce((n, c) => n + c.videos.filter((v) => v.fresh).length, 0))
  // Свернутый канал показывает только новое, развёрнутый — всё, что есть.
  const listed = (c: Channel) => (shown[c.id] ? c.videos : c.videos.filter((v) => v.fresh))
</script>

<h2>Подписки</h2>
<button class="act wide" id="subs-follow" disabled={subs.busy} onclick={() => send('subsFollow')}>Следить за автором открытой страницы</button>
{#if subs.status}<p class="hint" id="subs-status">{subs.status}</p>{/if}
{#if !subs.channels.length}
  <p class="hint">Откройте канал или ролик на YouTube и нажмите кнопку выше. Новые ролики будут проверяться раз в сутки при запуске, без шортов.</p>
{:else}
  <div class="two">
    <button class="act" id="subs-check" disabled={subs.busy} onclick={() => send('subsCheck')}>Проверить сейчас</button>
    <button class="act" id="subs-seen" disabled={!fresh} onclick={() => send('subsSeen')}>Всё просмотрено</button>
  </div>
{/if}

{#each subs.channels as c (c.id)}
  <section>
    <button class="head" aria-expanded={!!shown[c.id]} onclick={() => (shown[c.id] = !shown[c.id])}>
      <span>{c.title}</span>
      {#if c.videos.some((v) => v.fresh)}<b>{c.videos.filter((v) => v.fresh).length}</b>{/if}
    </button>
    {#each listed(c) as v (v.id)}
      <button class="video" class:fresh={v.fresh} onclick={() => send('subsOpen', { id: v.id })}><span>{v.title}</span><small>{v.date}</small></button>
    {/each}
    {#if shown[c.id]}
      <label><input type="checkbox" data-kids={c.id} checked={c.kids} onchange={(e) => send('subsKids', { id: c.id, on: e.currentTarget.checked })} />Для детей</label>
      <button class="act" onclick={() => send('subsRemove', { id: c.id })}>Отписаться</button>
    {/if}
  </section>
{/each}

<section id="kids">
  <h3>Детский режим</h3>
  <p class="hint">Только ролики каналов с отметкой «Для детей»: без вкладок, адресной строки и рекомендаций. Выйти можно по паролю.</p>
  <form onsubmit={(e) => (e.preventDefault(), send('kidsStart', { password }), (password = ''))}>
    <input id="kids-pass" type="password" placeholder={subs.kidsReady ? 'Новый пароль (можно не менять)' : 'Придумайте пароль'} bind:value={password} autocomplete="new-password" />
    <button class="act wide" id="kids-start" disabled={!subs.channels.some((c) => c.kids) || (!subs.kidsReady && password.length < 4)}>Включить детский режим</button>
  </form>
  {#if !subs.channels.some((c) => c.kids)}<p class="hint">Сначала разверните канал и отметьте «Для детей».</p>{/if}
</section>

<style>
  button {
    box-sizing: border-box;
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--field);
    color: inherit;
    font: inherit;
    cursor: pointer;
  }
  button:disabled {
    opacity: 0.5;
    cursor: default;
  }
  .act {
    min-height: 32px;
    padding: 4px 10px;
  }
  .wide,
  .head,
  .video {
    width: 100%;
  }
  .two {
    display: flex;
    gap: 6px;
    margin-top: 6px;
  }
  .two button {
    flex: 1;
  }
  section {
    margin-top: 10px;
  }
  .head,
  .video {
    display: flex;
    justify-content: space-between;
    gap: 8px;
    padding: 6px 10px;
    text-align: left;
  }
  .head b {
    flex: none;
    padding: 0 7px;
    border-radius: 9px;
    background: var(--text);
    color: var(--surface);
  }
  .video {
    flex-direction: column;
    gap: 2px;
    margin-top: 4px;
    background: var(--surface);
  }
  .video.fresh {
    border-left: 3px solid var(--warning);
  }
  .video small,
  .hint {
    font-size: 12px;
    opacity: 0.72;
  }
  label {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 6px 0;
  }
  input:not([type='checkbox']) {
    box-sizing: border-box;
    width: 100%;
    min-height: 32px;
    margin-bottom: 6px;
    padding: 4px 10px;
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--surface);
    color: inherit;
    font: inherit;
  }
</style>
