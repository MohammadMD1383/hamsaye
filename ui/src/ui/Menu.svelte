<script lang="ts">
  import { fade, scale } from 'svelte/transition'
  import { backOut } from 'svelte/easing'
  import { Plus } from '@lucide/svelte'
  import { S, t } from '../lib/store.svelte'
  import { quick } from '../lib/emoji'
  import Emoji from './Emoji.svelte'
  let el: HTMLElement | undefined = $state()
  let pos = $state({ x: 0, y: 0, o: 'top left' })
  let all = $state(false)
  $effect(() => {
    if (!el || !S.menu) return
    void all
    const { offsetWidth: w, offsetHeight: h } = el
    const m = S.menu
    const rtl = document.dir === 'rtl'
    let x = rtl ? m.x - w : m.x
    x = Math.max(8, Math.min(innerWidth - w - 8, x))
    const y = m.y + h > innerHeight - 8 ? Math.max(8, Math.min(m.y - h, innerHeight - h - 8)) : m.y
    pos = { x, y, o: `${y < m.y ? 'bottom' : 'top'} ${rtl ? 'right' : 'left'}` }
    el.querySelector<HTMLElement>('.it')?.focus()
  })
  const close = () => {
    S.menu = null
    all = false
  }
  function key(e: KeyboardEvent) {
    if (e.key === 'Escape') return close()
    if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp') return
    const l = [...el!.querySelectorAll<HTMLElement>('.it')]
    const i = l.indexOf(document.activeElement as HTMLElement)
    l[(i + (e.key === 'ArrowDown' ? 1 : -1) + l.length) % l.length]?.focus()
    e.preventDefault()
  }
</script>

{#if S.menu}
  <div class="back" onpointerdown={close} oncontextmenu={(e) => (e.preventDefault(), close())} role="presentation" transition:fade={{ duration: 90 }}></div>
  <div class="menu" bind:this={el} style="left:{pos.x}px;top:{pos.y}px;transform-origin:{pos.o}" role="menu" tabindex="-1" onkeydown={key} in:scale={{ start: 0.86, duration: 200, easing: backOut }} out:fade={{ duration: 80 }}>
    {#if S.menu.quick}
      {#if all}
        <Emoji pick={(e) => (S.menu?.quick?.(e), close())} />
      {:else}
        <div class="quick">
          {#each quick as e, i}<button style="animation-delay:{i * 22}ms" onclick={() => (S.menu?.quick?.(e), close())}>{e}</button>{/each}
          <button class="plus" onclick={() => (all = true)} aria-label={t('more')}><Plus size={18} /></button>
        </div>
      {/if}
    {/if}
    {#if !all}
      {#each S.menu.items.filter(Boolean) as i}
        <button class="it" class:bad={i.bad} role="menuitem" onclick={() => (close(), i.do())}>{#if i.icon}<i.icon size={18} />{/if}<span>{i.label}</span></button>
      {/each}
    {/if}
  </div>
{/if}

<style>
  .back { position: fixed; inset: 0; z-index: 60; }
  .menu { position: fixed; z-index: 61; min-width: 200px; padding: 6px; background: var(--raise); border-radius: 18px; box-shadow: var(--shadow); outline: none; max-height: calc(100vh - 16px); overflow: auto; }
  .it { display: flex; align-items: center; gap: 12px; width: 100%; padding: 9px 12px; border-radius: 12px; font-weight: 500; }
  .it :global(svg) { color: var(--dim); flex: none; }
  .it:hover, .it:focus { background: var(--hover); outline: none; }
  .it.bad, .it.bad :global(svg) { color: var(--bad); }
  .quick { display: flex; gap: 1px; padding: 2px 2px 7px; margin-bottom: 5px; border-bottom: 1px solid var(--line); }
  .quick button { width: 38px; height: 38px; font-size: 23px; line-height: 1; border-radius: 12px; display: grid; place-items: center; animation: pop 0.32s var(--ease) backwards; transition: transform 0.18s var(--ease); }
  .quick button:hover { transform: scale(1.28); }
  .quick .plus { color: var(--dim); background: var(--hover); border-radius: 50%; width: 32px; height: 32px; margin: 3px; }
  @keyframes pop { from { transform: scale(0.2) translateY(12px); opacity: 0; } }
</style>
