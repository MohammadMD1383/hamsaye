<script lang="ts">
  import { groups, recent, used } from '../lib/emoji'
  let { pick }: { pick: (e: string) => void } = $props()
  const r = recent()
  let at = $state(0)
  let box: HTMLElement
  const go = (i: number) => {
    at = i
    box.querySelectorAll('.g')[i + (r.length ? 1 : 0)]?.scrollIntoView({ block: 'start', behavior: 'smooth' })
  }
</script>

<div class="em">
  <div class="tabs">{#each groups as [i], n}<button class:on={at === n} onclick={() => go(n)}>{i}</button>{/each}</div>
  <div class="scroll list" bind:this={box}>
    {#if r.length}<div class="g">{#each r as e}<button onclick={() => pick(e)}>{e}</button>{/each}</div>{/if}
    {#each groups as [, l]}<div class="g">{#each l as e}<button onclick={() => (used(e), pick(e))}>{e}</button>{/each}</div>{/each}
  </div>
</div>

<style>
  .em { width: 322px; max-width: 88vw; }
  .tabs { display: flex; justify-content: space-between; padding-bottom: 6px; border-bottom: 1px solid var(--line); }
  .tabs button { font-size: 19px; width: 36px; height: 34px; text-align: center; border-radius: 10px; filter: grayscale(0.9); opacity: 0.7; transition: 0.15s; }
  .tabs button:hover, .tabs .on { filter: none; opacity: 1; background: var(--hover); }
  .list { height: 246px; padding-top: 4px; }
  .g { display: grid; grid-template-columns: repeat(8, 1fr); padding-bottom: 8px; margin-bottom: 6px; border-bottom: 1px solid var(--line); content-visibility: auto; contain-intrinsic-size: 300px; }
  .g button { font-size: 24px; line-height: 1; height: 38px; text-align: center; border-radius: 10px; transition: transform 0.15s var(--ease), background 0.15s; }
  .g button:hover { background: var(--hover); transform: scale(1.18); }
</style>
