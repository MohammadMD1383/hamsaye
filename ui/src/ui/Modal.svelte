<script lang="ts">
  import { X } from '@lucide/svelte'
  import { fade, scale, fly } from 'svelte/transition'
  import { backOut, cubicOut } from 'svelte/easing'
  import { S, t } from '../lib/store.svelte'
  let { title = '', close = () => (S.modal = null), wide = false, children, foot }: { title?: string; close?: () => void; wide?: boolean; children: any; foot?: any } = $props()
  let box: HTMLElement
  $effect(() => {
    const was = document.activeElement as HTMLElement | null
    ;(box.querySelector<HTMLElement>('[data-first]') ?? box).focus()
    return () => was?.focus?.()
  })
  function key(e: KeyboardEvent) {
    if (e.key === 'Escape') {
      e.stopPropagation()
      close()
    }
    if (e.key === 'Tab') {
      const f = [...box.querySelectorAll<HTMLElement>('button,input,textarea,select,a[href]')].filter((x) => !(x as any).disabled && x.offsetParent)
      if (!f.length) return
      const i = f.indexOf(document.activeElement as HTMLElement)
      if (e.shiftKey && i <= 0) (e.preventDefault(), f.at(-1)!.focus())
      else if (!e.shiftKey && i === f.length - 1) (e.preventDefault(), f[0].focus())
    }
  }
  const go = (n: Element) => (S.narrow ? fly(n, { y: 300, duration: 280, easing: cubicOut }) : scale(n, { start: 0.93, duration: 260, easing: backOut }))
</script>

<div class="veil" transition:fade={{ duration: 150 }} onclick={(e) => e.target === e.currentTarget && close()} role="presentation">
  <div class="box" class:wide bind:this={box} role="dialog" aria-modal="true" aria-label={title} tabindex="-1" onkeydown={key} in:go out:fade={{ duration: 100 }}>
    <header><h2 class="cut">{title}</h2><button class="ico" onclick={close} aria-label={t('close')}><X size={20} /></button></header>
    <div class="scroll body">{@render children()}</div>
    {#if foot}<footer>{@render foot()}</footer>{/if}
  </div>
</div>

<style>
  .veil { position: fixed; inset: 0; z-index: 50; display: grid; place-items: center; background: #05141799; padding: 20px; }
  .box { width: min(430px, 100%); max-height: min(720px, 100%); display: flex; flex-direction: column; background: var(--side); border-radius: 22px; box-shadow: var(--shadow); overflow: hidden; outline: none; }
  .box.wide { width: min(620px, 100%); }
  header { display: flex; align-items: center; justify-content: space-between; padding: 14px 12px 8px 22px; padding-inline: 22px 12px; }
  h2 { font-size: 1.15em; font-weight: 700; }
  .body { padding: 6px 22px 20px; flex: 1; }
  footer { display: flex; justify-content: flex-end; gap: 8px; padding: 12px 22px 18px; }
  @media (max-width: 760px) { .veil { padding: 0; align-items: end; } .box, .box.wide { width: 100%; max-height: 92%; border-radius: 22px 22px 0 0; padding-bottom: env(safe-area-inset-bottom); } }
</style>
