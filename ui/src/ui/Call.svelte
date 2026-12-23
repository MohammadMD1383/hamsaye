<script lang="ts">
  import { Mic, MicOff, Phone, PhoneOff, ScreenShare, ScreenShareOff, Video, VideoOff } from '@lucide/svelte'
  import { fade, fly } from 'svelte/transition'
  import { accept, C, canShare, hangup, R, toggleCam, toggleMic, toggleScreen } from '../lib/call.svelte'
  import { dur } from '../lib/format'
  import { people, t } from '../lib/store.svelte'
  import Avatar from './Avatar.svelte'
  const p = $derived(people.get(C.user))
  let now = $state(Date.now())
  $effect(() => { if (C.st === 'live') { const i = setInterval(() => (now = Date.now()), 500); return () => clearInterval(i) } })
  const src = (n: HTMLMediaElement, s: MediaStream | null) => { n.srcObject = s; return { update: (x: MediaStream | null) => { if (n.srcObject !== x) n.srcObject = x } } }
  const seen = $derived(C.st === 'live' && R.video && !!C.remote?.getVideoTracks().length)
</script>

{#if C.st !== 'idle'}
  <div class="c" transition:fade={{ duration: 200 }} role="dialog" aria-label={t('call')}>
    {#if C.remote}<!-- svelte-ignore a11y_media_has_caption --><video class="far" class:seen use:src={C.remote} autoplay playsinline></video>{/if}
    {#if !seen}<div class="mid"><div class="rings" class:live={C.st === 'live'}><i></i><i></i><i></i><Avatar id={C.user} name={p?.name} src={p?.avatar} size={136} /></div><h2 dir="auto">{p?.name}</h2><p>{C.st === 'live' ? dur((now - C.since) / 1000) : C.st === 'ringing' ? t(C.video ? 'incoming_v' : 'incoming') : C.st === 'connecting' ? t('connecting') : t('calling')}</p></div>{:else}<span class="clk">{p?.name} · {dur((now - C.since) / 1000)}</span>{/if}
    {#if C.local && (C.cam || C.screen)}<!-- svelte-ignore a11y_media_has_caption --><video class="near" class:mir={C.cam} use:src={C.local} autoplay playsinline muted in:fly={{ y: 30, duration: 260 }}></video>{/if}
    <div class="bar" in:fly={{ y: 40, duration: 320 }}>
      {#if C.st === 'ringing'}<button class="b no" onclick={hangup} aria-label={t('decline')}><PhoneOff size={27} /></button><button class="b yes" onclick={accept} aria-label={t('accept')}><Phone size={27} /></button>
      {:else}<button class="b" class:off={!C.mic} onclick={toggleMic} aria-label={t('mic')} aria-pressed={C.mic}>{#if C.mic}<Mic size={24} />{:else}<MicOff size={24} />{/if}</button><button class="b" class:off={!C.cam} onclick={toggleCam} aria-label={t('camera')} aria-pressed={C.cam} disabled={C.st !== 'live'}>{#if C.cam}<Video size={24} />{:else}<VideoOff size={24} />{/if}</button>{#if canShare}<button class="b" class:off={!C.screen} onclick={toggleScreen} aria-label={t('share')} aria-pressed={C.screen} disabled={C.st !== 'live'}>{#if C.screen}<ScreenShareOff size={24} />{:else}<ScreenShare size={24} />{/if}</button>{/if}<button class="b no" onclick={hangup} aria-label={t('hangup')}><PhoneOff size={26} /></button>{/if}
    </div>
  </div>
{/if}

<style>
  .c { position: fixed; inset: 0; z-index: 80; background: #0a3239; color: #fff; display: grid; place-items: center; overflow: hidden; } .far { position: absolute; inset: 0; width: 100%; height: 100%; object-fit: contain; background: #061a1e; opacity: 0; transition: opacity 0.4s; } .far.seen { opacity: 1; } .near { position: absolute; inset-inline-end: 20px; inset-block-start: calc(20px + env(safe-area-inset-top)); width: min(230px, 32vw); border-radius: 18px; box-shadow: var(--shadow); background: #000; } .mir { transform: scaleX(-1); }
  .mid { display: grid; justify-items: center; gap: 10px; margin-bottom: 110px; } h2 { font-size: 1.8em; margin-top: 24px; } p { opacity: 0.8; font-variant-numeric: tabular-nums; } .rings { position: relative; display: grid; place-items: center; } .rings i { position: absolute; inset: 0; border-radius: 50%; background: #f0b04a; opacity: 0; animation: r 2.4s ease-out infinite; } .rings i:nth-child(2) { animation-delay: 0.8s; } .rings i:nth-child(3) { animation-delay: 1.6s; } .rings.live i { animation: none; } @keyframes r { 0% { opacity: 0.35; transform: scale(1); } 100% { opacity: 0; transform: scale(1.9); } }
  .clk { position: absolute; inset-block-start: calc(22px + env(safe-area-inset-top)); inset-inline-start: 24px; background: #0007; padding: 4px 14px; border-radius: 12px; } .bar { position: absolute; bottom: calc(38px + env(safe-area-inset-bottom)); display: flex; gap: 18px; } .b { width: 64px; height: 64px; border-radius: 24px; background: #ffffff2b; display: grid; place-items: center; transition: 0.2s var(--ease); } .b:hover:not(:disabled) { background: #ffffff45; } .b:active { transform: scale(0.9); } .b.off { background: #ffffff14; color: #ffffffa8; } .b.no { background: #d9453a; } .b.yes { background: #2ba56d; animation: sh 1.3s infinite; } @keyframes sh { 0%, 60%, 100% { rotate: 0deg; } 10%, 30%, 50% { rotate: 9deg; } 20%, 40% { rotate: -9deg; } }
</style>
