<script lang="ts">
  import { send } from './host'

  // Значок звука на вкладке: играет или выключен. Нажатие переключает. Где вкладке тесно, стоит кружком в углу.
  let { id, state }: { id: number; state: 'playing' | 'muted' } = $props()
  let off = $derived(state === 'muted')
</script>

<button class="sound" class:muted={off} title={off ? 'Звук выключен: нажмите, чтобы включить' : 'Играет звук: нажмите, чтобы выключить'} aria-pressed={off} onclick={() => send('mute', { id })}>
  <svg viewBox="0 0 20 20" width="14" height="14" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linejoin="round" stroke-linecap="round" aria-hidden="true">
    <path d="M4 8h3l4-3.5v11L7 12H4z" />
    <path d={off ? 'm13.6 7.8 3.6 4.4m0-4.4-3.6 4.4' : 'M14.2 7.2a4.2 4.2 0 0 1 0 5.6m2-7.6a6.8 6.8 0 0 1 0 9.6'} />
  </svg>
</button>

<style>
  .sound {
    display: flex;
    flex: none;
    align-self: center;
    align-items: center;
    justify-content: center;
    width: 24px;
    height: 24px;
    padding: 0;
    app-region: no-drag;
  }
  .muted {
    color: var(--danger);
  }
</style>
