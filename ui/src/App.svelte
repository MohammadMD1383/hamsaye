<script lang="ts">
  import { fly, fade } from 'svelte/transition'
  import { chats, isRtl, lang, S, t } from './lib/store.svelte'
  import Call from './ui/Call.svelte'
  import ChatView from './ui/ChatView.svelte'
  import Info from './ui/Info.svelte'
  import Menu from './ui/Menu.svelte'
  import Modals from './ui/Modals.svelte'
  import Settings from './ui/Settings.svelte'
  import Setup from './ui/Setup.svelte'
  import Sidebar from './ui/Sidebar.svelte'
  import Viewer from './ui/Viewer.svelte'
  let dark = $state(matchMedia('(prefers-color-scheme: dark)').matches)
  matchMedia('(prefers-color-scheme: dark)').onchange = (e) => (dark = e.matches)
  $effect(() => {
    const r = document.documentElement
    r.lang = lang()
    r.dir = document.dir = isRtl() ? 'rtl' : 'ltr'
    const th = S.settings.theme ?? 'auto'
    r.dataset.theme = th === 'auto' ? (dark ? 'dark' : 'light') : th
    r.dataset.accent = S.settings.accent ?? 'teal'
    r.style.setProperty('--fs', (S.settings.fs ?? 15) + 'px')
  })
  const c = $derived(S.open ? chats.get(S.open) : undefined)
  const w = $derived(Math.max(280, Math.min(480, S.settings.side ?? 350)))
  let drag = $state(false)
  const slide = (n: Element) => (S.narrow ? fly(n, { x: isRtl() ? -innerWidth : innerWidth, duration: 260, opacity: 1 }) : fade(n, { duration: 120 }))
</script>

<svelte:window onkeydown={(e) => { if ((e.ctrlKey || e.metaKey) && e.code === 'KeyK') { e.preventDefault(); document.getElementById('find')?.focus() } }} oncontextmenu={(e) => { if (!(e.target as HTMLElement).closest('input,textarea,a')) e.preventDefault() }} onpointermove={(e) => { if (drag) S.settings.side = isRtl() ? innerWidth - e.clientX : e.clientX }} onpointerup={() => { if (drag) { drag = false; import('./lib/store.svelte').then((s) => s.setting({ side: w })) } }} />

{#if S.loaded}
  {#if !S.ready}<Setup />
  {:else}
    <div class="app" class:narrow={S.narrow} class:drag style="--w:{w}px" in:fade={{ duration: 200 }}>
      <div class="side">{#if S.panel === 'settings'}<div class="layer" in:fly={{ x: isRtl() ? 40 : -40, duration: 220 }} out:fade={{ duration: 80 }}><Settings /></div>{:else}<div class="layer" in:fade={{ duration: 120 }}><Sidebar /></div>{/if}</div>
      {#if !S.narrow}<div class="grip" role="separator" aria-orientation="vertical" onpointerdown={() => (drag = true)}></div>{/if}
      {#if c}<main transition:slide><ChatView {c} /></main>{:else if !S.narrow}<main class="none"><div class="win" aria-hidden="true"><i></i><i></i><i></i><i></i></div><p>{t('pick_chat')}</p></main>{/if}
      {#if c && S.panel === 'info'}<div class="info" transition:fly={{ x: isRtl() ? -340 : 340, duration: 240, opacity: 1 }}><Info {c} /></div>{/if}
    </div>
  {/if}
{/if}
<Modals /><Menu /><Viewer /><Call />
{#if S.toast}<div class="toast" class:bad={S.toast.bad} role="status" transition:fly={{ y: 24, duration: 220 }}>{S.toast.text}</div>{/if}

<style>
  .app { display: flex; height: 100%; } .drag { cursor: col-resize; } .side { position: relative; width: var(--w); flex: none; border-inline-end: 1px solid var(--line); overflow: hidden; } .layer { position: absolute; inset: 0; } .grip { width: 9px; margin-inline: -5px -4px; z-index: 8; cursor: col-resize; touch-action: none; } main { flex: 1; min-width: 0; } .info { width: 340px; flex: none; }
  .narrow { position: relative; } .narrow .side { width: 100%; border: 0; } .narrow main, .narrow .info { position: absolute; inset: 0; width: 100%; z-index: 10; }
  @media (max-width: 1080px) and (min-width: 761px) { .info { position: absolute; inset-block: 0; inset-inline-end: 0; z-index: 12; box-shadow: var(--shadow); } }
  .none { display: grid; place-content: center; justify-items: center; gap: 18px; background: var(--bg); color: var(--dim); } .win { display: grid; grid-template-columns: 1fr 1fr; gap: 9px; padding: 20px 16px 14px; border-radius: 62px 62px 14px 14px; background: color-mix(in srgb, var(--acc) 15%, transparent); } .win i { width: 38px; height: 46px; border-radius: 6px; background: color-mix(in srgb, var(--acc) 24%, transparent); } .win i:nth-child(1) { border-start-start-radius: 38px; } .win i:nth-child(2) { border-start-end-radius: 38px; background: var(--sun); animation: gl 5s infinite alternate ease-in-out; } @keyframes gl { 0%, 60% { opacity: 1; } 100% { opacity: 0.6; } }
  .toast { position: fixed; z-index: 90; inset-inline: 0; margin: auto; width: fit-content; max-width: min(440px, calc(100% - 32px)); bottom: calc(92px + env(safe-area-inset-bottom)); padding: 11px 20px; border-radius: 15px; background: var(--ink); color: var(--side); font-weight: 550; box-shadow: var(--shadow); text-align: center; } .toast.bad { background: var(--bad); color: #fff; }
</style>
