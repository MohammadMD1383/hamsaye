<script lang="ts">
  import { ChevronLeft, ChevronRight, Download, X } from '@lucide/svelte'
  import { fade, scale } from 'svelte/transition'
  import { fileUrl } from '../lib/api'
  import { bytes } from '../lib/format'
  import { num, S, t } from '../lib/store.svelte'
  const v = $derived(S.viewer!)
  const f = $derived(v.list[v.i])
  let z = $state(1), x = $state(0), y = $state(0), drag = $state(false)
  let last = { x: 0, y: 0 }, moved = false
  const go = (d: number) => { const n = v.i + d; if (n >= 0 && n < v.list.length) { S.viewer!.i = n; z = 1; x = y = 0 } }
  const close = () => { S.viewer = null; z = 1; x = y = 0 }
  function wheel(e: WheelEvent) { e.preventDefault(); z = Math.max(1, Math.min(8, z * (e.deltaY < 0 ? 1.18 : 0.85))); if (z === 1) x = y = 0 }
</script>

<svelte:window onkeydown={(e) => { if (!S.viewer) return; if (e.key === 'Escape') { e.stopImmediatePropagation(); close() } if (e.key === 'ArrowLeft') go(-1); if (e.key === 'ArrowRight') go(1) }} />
{#if S.viewer && f}
  <div class="v" transition:fade={{ duration: 160 }} role="dialog" aria-label={f.name} dir="ltr">
    <header><span class="grow"><b class="cut" style="display:block" dir="auto">{f.name}</b><small>{f.w}×{f.h} · {bytes(f.size)}{v.list.length > 1 ? ` · ${num(v.i + 1)} / ${num(v.list.length)}` : ''}</small></span><a class="ico" href={fileUrl(f.root, true)} download={f.name} aria-label={t('save_file')}><Download size={21} /></a><button class="ico" onclick={close} aria-label={t('close')}><X size={23} /></button></header>
    <!-- svelte-ignore a11y_no_static_element_interactions, a11y_click_events_have_key_events -->
    <div class="st" onwheel={wheel} onclick={(e) => { if (e.target === e.currentTarget && !moved) close() }} ondblclick={() => { z = z > 1 ? 1 : 2.5; x = y = 0 }} onpointerdown={(e) => { drag = z > 1; moved = false; last = { x: e.clientX, y: e.clientY } }} onpointermove={(e) => { if (drag) { x += e.clientX - last.x; y += e.clientY - last.y; last = { x: e.clientX, y: e.clientY }; moved = true } }} onpointerup={(e) => { if (!drag && z === 1 && e.pointerType !== 'mouse' && Math.abs(e.clientX - last.x) > 50) go(e.clientX < last.x ? 1 : -1); drag = false }}>
      {#key f.root}{#if f.mime.startsWith('video/')}<!-- svelte-ignore a11y_media_has_caption --><video src={fileUrl(f.root)} controls autoplay in:scale={{ start: 0.94, duration: 200 }}></video>{:else}<img src={fileUrl(f.root)} alt={f.name} draggable="false" class:drag style="transform:translate({x}px,{y}px) scale({z});cursor:{z > 1 ? 'grab' : 'zoom-in'}" in:fade={{ duration: 180 }} />{/if}{/key}
    </div>
    {#if v.i > 0}<button class="nav l" onclick={() => go(-1)} aria-label="←"><ChevronLeft size={30} /></button>{/if}{#if v.i < v.list.length - 1}<button class="nav r" onclick={() => go(1)} aria-label="→"><ChevronRight size={30} /></button>{/if}
  </div>
{/if}

<style>
  .v { position: fixed; inset: 0; z-index: 70; background: #060e10f2; color: #fff; display: flex; flex-direction: column; } header { display: flex; align-items: center; gap: 6px; padding: calc(10px + env(safe-area-inset-top)) 14px 10px 20px; } small { opacity: 0.7; } .ico { color: #fff; } .ico:hover { background: #fff2; color: #fff; } .st { flex: 1; min-height: 0; display: grid; place-items: center; overflow: hidden; padding: 0 16px 16px; touch-action: none; } img, video { max-width: 100%; max-height: calc(100vh - 100px); object-fit: contain; border-radius: 6px; transition: transform 0.18s ease-out; } img.drag { transition: none; } .nav { position: absolute; top: 50%; translate: 0 -50%; width: 54px; height: 54px; border-radius: 50%; background: #0006; display: grid; place-items: center; } .nav:hover { background: #fff3; } .l { left: 16px; } .r { right: 16px; }
</style>
