<script lang="ts">
  import { send } from './host'
  import Icon from './Icon.svelte'

  // Значок звука на вкладке: играет или выключен. Нажатие переключает. Где вкладке тесно, стоит кружком в углу.
  let { id, state }: { id: number; state: 'playing' | 'muted' } = $props()
  let off = $derived(state === 'muted')
</script>

<button class="sound" class:muted={off} title={off ? 'Звук выключен: нажмите, чтобы включить' : 'Играет звук: нажмите, чтобы выключить'} aria-pressed={off} onclick={() => send('mute', { id })}>
  <Icon name={off ? 'muted' : 'sound'} size={14} />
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
