<script lang="ts">
  import { Clock, Package } from '@lucide/svelte'
  import { t } from '../lib/store.svelte'
  let { r }: { r?: { d: number; r: number; of: number; c: boolean } } = $props()
  const st = $derived(!r || r.of === 0 ? '' : r.r >= r.of ? 'read' : r.d >= r.of ? 'got' : r.d > 0 ? 'sent' : r.c ? 'courier' : 'wait')
  const tip = $derived(st === 'read' ? t('t_read') : st === 'got' ? t('t_got') : st === 'sent' ? t('t_sent') : st === 'courier' ? t('t_courier') : t('t_wait'))
</script>

{#if st}
  <span class="tk {st}" title={tip} role="img" aria-label={tip}>
    {#if st === 'wait'}<Clock size={13} />
    {:else if st === 'courier'}<Package size={14} />
    {:else}
      <svg viewBox="0 0 20 12" width="18" height="11" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round">
        <path d="M1.5 6.5 5 10 12 2" />{#if st !== 'sent'}<path class="two" d="M9.2 9 10.2 10 18 2" />{/if}
      </svg>
    {/if}
  </span>
{/if}

<style>
  .tk { display: inline-grid; place-items: center; opacity: 0.8; }
  .read { opacity: 1; color: var(--tick, var(--sun)); }
  .two { stroke-dasharray: 14; animation: draw 0.3s ease-out; }
  @keyframes draw { from { stroke-dashoffset: 14; } }
</style>
