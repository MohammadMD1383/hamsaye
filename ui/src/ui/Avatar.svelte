<script lang="ts">
  import { Bookmark, Megaphone, DoorOpen } from '@lucide/svelte'
  import { hue } from '../lib/format'
  let { id, name = '', src = '', size = 48, on = null, kind = '' }: { id: string; name?: string; src?: string; size?: number; on?: string | null; kind?: string } = $props()
  const letter = $derived([...name.trim()].slice(0, 1).join('').toUpperCase())
</script>

<span class="av" class:group={kind && kind !== 'dm'} style="--s:{size}px;--h:{hue(id)}" class:self={kind === 'self'}>
  {#if kind === 'self'}<Bookmark size={size * 0.44} />
  {:else if src}<img {src} alt="" draggable="false" />
  {:else if kind === 'channel'}<Megaphone size={size * 0.42} />
  {:else if kind === 'public'}<DoorOpen size={size * 0.44} />
  {:else}{letter}{/if}
  {#if on}<i class={on}></i>{/if}
</span>

<style>
  .av { position: relative; display: inline-grid; place-items: center; width: var(--s); height: var(--s); flex: none; border-radius: 50%; color: #fff; font-weight: 650; font-size: calc(var(--s) * 0.42); line-height: 1; background: oklch(0.58 0.105 var(--h)); }
  .av.group { border-radius: 32%; }
  .av.self { background: var(--acc); color: var(--acc-ink); }
  img { width: 100%; height: 100%; object-fit: cover; border-radius: inherit; }
  i { position: absolute; inset-block-end: 0; inset-inline-end: 0; width: max(9px, calc(var(--s) * 0.26)); aspect-ratio: 1; border-radius: 50%; border: 2.5px solid var(--side); background: var(--good); }
  i.away { background: var(--sun); }
  i.dnd { background: var(--bad); }
</style>
