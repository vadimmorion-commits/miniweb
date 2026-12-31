<script lang="ts">
  import { draw, type IconName } from './icons'
  import { look } from './look.svelte'

  // Значок выбранного набора. Подписи у него нет: кнопку называет её `title`.
  let { name, size = 16 }: { name: IconName; size?: number } = $props()
</script>

<svg class="i i-{look.icons} ic-{name}" viewBox="0 0 20 20" width={size} height={size} aria-hidden="true">{@html draw(name, look.icons)}</svg>
