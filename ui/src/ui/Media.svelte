<script lang="ts">
  import { onDestroy } from 'svelte'
  import { ArrowDown, Check, FileText, Pause, Play, X, FolderOpen, FileArchive, FileAudio, FileVideo, FileImage } from '@lucide/svelte'
  import { fileUrl } from '../lib/api'
  import { bytes, dur } from '../lib/format'
  import { act, fileSt, num, S, t, type FileRef } from '../lib/store.svelte'
  let { files, mine = false }: { files: FileRef[]; mine?: boolean } = $props()
  const vis = $derived(files.filter((f) => !f.voice && /^(image|video)\//.test(f.mime) && f.w))
  const rest = $derived(files.filter((f) => !vis.includes(f)))
  let now = $state<Record<string, { at: number; d: number; on: boolean; rate: number }>>({})
  const els: Record<string, HTMLAudioElement> = {}
  onDestroy(() => Object.values(els).forEach((a) => a.pause()))

  function tap(f: FileRef) {
    const s = fileSt(f)
    if (s.s === 'loading') return act('file.cancel', { root: f.root })
    if (s.s === 'remote') return act('file.get', { root: f.root, keep: !/^(image|audio)\//.test(f.mime) })
    if (vis.includes(f)) S.viewer = { list: vis.filter((x) => fileSt(x).s === 'have'), i: vis.filter((x) => fileSt(x).s === 'have').indexOf(f) }
    else open(f)
  }
  async function open(f: FileRef, reveal = false) {
    if (!(await act('file.open', { root: f.root, reveal }))) save(f)
  }
  function save(f: FileRef) {
    const a = document.createElement('a')
    a.href = fileUrl(f.root, true)
    a.download = f.name
    a.click()
  }
  function play(f: FileRef) {
    if (fileSt(f).s !== 'have') return tap(f)
    let a = els[f.root]
    if (!a) {
      a = els[f.root] = new Audio(fileUrl(f.root))
      now[f.root] = { at: 0, d: f.dur ?? 0, on: false, rate: 1 }
      a.ontimeupdate = () => (now[f.root].at = a.currentTime)
      a.onloadedmetadata = () => isFinite(a.duration) && (now[f.root].d = a.duration)
      a.onplay = () => { document.querySelectorAll('audio'); window.dispatchEvent(new CustomEvent('play1', { detail: a })); now[f.root].on = true }
      a.onpause = () => (now[f.root].on = false)
      a.onended = () => (now[f.root].at = 0)
      window.addEventListener('play1', (e: any) => e.detail !== a && a.pause())
    }
    a.paused ? a.play() : a.pause()
  }
  function seek(f: FileRef, e: MouseEvent) {
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect()
    if (els[f.root]) els[f.root].currentTime = ((e.clientX - r.left) / r.width) * now[f.root].d
  }
  function speed(f: FileRef) {
    const n = now[f.root]
    if (!n) return
    n.rate = n.rate === 1 ? 1.5 : n.rate === 1.5 ? 2 : 1
    els[f.root].playbackRate = n.rate
  }
  const icon = (f: FileRef) => (f.mime.startsWith('audio/') ? FileAudio : f.mime.startsWith('video/') ? FileVideo : f.mime.startsWith('image/') ? FileImage : /zip|rar|7z|tar|gz/.test(f.name) ? FileArchive : FileText)
  const ratio = (f: FileRef) => Math.max(0.55, Math.min(2.1, (f.w ?? 4) / (f.h ?? 3)))
</script>

{#snippet ring(p: number)}
  <svg class="ring" viewBox="0 0 44 44"><circle cx="22" cy="22" r="19" /><circle class="p" cx="22" cy="22" r="19" style="stroke-dashoffset:{119.4 * (1 - Math.max(0.03, p))}" /></svg>
{/snippet}

{#if vis.length}
  <div class="grid n{Math.min(vis.length, 4)}" class:many={vis.length > 1} style={vis.length === 1 ? `aspect-ratio:${ratio(vis[0])};width:${Math.round(Math.min(380, 400 * ratio(vis[0]), Math.max(190, vis[0].w ?? 380)))}px` : ''}>
    {#each vis as f, i (f.root + i)}
      {@const s = fileSt(f)}
      <button class="pic" onclick={() => tap(f)} aria-label={f.name}>
        {#if f.thumb}<img class="blur" src={f.thumb} alt="" draggable="false" />{/if}
        {#if s.s === 'have'}
          {#if f.mime.startsWith('image/')}<img class="full" src={fileUrl(f.root)} alt={f.name} loading="lazy" decoding="async" draggable="false" />{:else}<span class="big"><Play size={26} fill="currentColor" /></span>{/if}
        {:else if s.s === 'loading'}<span class="big">{@render ring(s.p ?? 0)}<X size={20} /></span>
        {:else}<span class="big"><ArrowDown size={24} /></span>{/if}
        {#if s.s !== 'have' || f.dur}<span class="tag">{f.dur ? dur(f.dur) : bytes(f.size)}{#if s.s === 'loading' && s.bps} · {bytes(s.bps)}/s{/if}</span>{/if}
      </button>
    {/each}
  </div>
{/if}
{#each rest as f (f.root)}
  {@const s = fileSt(f)}
  {#if f.voice}
    {@const n = now[f.root]}
    <div class="file voice">
      <button class="dot" onclick={() => play(f)} aria-label={t('voice')}>{#if s.s === 'loading'}{@render ring(s.p ?? 0)}<X size={18} />{:else if s.s === 'remote'}<ArrowDown size={20} />{:else if n?.on}<Pause size={20} fill="currentColor" />{:else}<Play size={20} fill="currentColor" />{/if}</button>
      <button class="wave" dir="ltr" onclick={(e) => (n ? seek(f, e) : play(f))} aria-label={t('voice')}>
        {#each f.wave ?? Array(48).fill(30) as v, i}<i class:past={n && n.at / n.d > i / 48} style="height:{12 + v * 0.88}%"></i>{/each}
      </button>
      <button class="t" onclick={() => speed(f)}>{dur(n && (n.on || n.at) ? n.at : (f.dur ?? 0))}{#if n && n.rate !== 1} ×{num(n.rate)}{/if}</button>
    </div>
  {:else}
    {@const I = icon(f)}
    <div class="file">
      <button class="dot sq" onclick={() => tap(f)} aria-label={s.s === 'have' ? t('open_file') : s.s === 'loading' ? t('cancel') : t('download')}>{#if s.s === 'loading'}{@render ring(s.p ?? 0)}<X size={18} />{:else if s.s === 'remote'}<ArrowDown size={21} />{:else}<I size={21} />{/if}</button>
      <button class="grow meta" onclick={() => tap(f)}><span class="nm" dir="auto">{f.name}</span><span class="sz">
        {#if s.s === 'loading'}{#if s.src}{bytes(s.done ?? 0)} / {bytes(f.size)}{#if s.bps} · {bytes(s.bps)}/s{/if}{#if (s.src ?? 0) > 1} · {t('from_n', { n: s.src })}{/if}{:else}{t('waiting_source')}{/if}
        {:else}{bytes(f.size)}{#if s.s === 'have' && !mine} <Check size={13} />{/if}{/if}</span></button>
      {#if s.s === 'have' && S.canPick}<button class="ico sm" onclick={() => open(f, true)} aria-label={t('show_folder')}><FolderOpen size={17} /></button>{/if}
    </div>
  {/if}
{/each}

<style>
  .grid { display: grid; gap: 3px; overflow: hidden; border-radius: 14px; max-width: 100%; }
  .many { width: 340px; grid-template-columns: 1fr 1fr; } .many .pic { aspect-ratio: 1; } .n3 .pic:first-child { grid-column: 1/3; aspect-ratio: 1.7; }
  .pic { position: relative; overflow: hidden; display: grid; place-items: center; background: color-mix(in srgb, currentColor 12%, transparent); }
  .pic img { position: absolute; inset: 0; width: 100%; height: 100%; object-fit: cover; }
  .blur { filter: blur(9px); transform: scale(1.12); } .full { animation: show 0.35s ease-out; } @keyframes show { from { opacity: 0; } }
  .big { position: relative; width: 52px; height: 52px; border-radius: 50%; background: #0008; color: #fff; display: grid; place-items: center; transition: transform 0.2s var(--ease); } .pic:hover .big { transform: scale(1.08); }
  .tag { position: absolute; inset-block-start: 7px; inset-inline-start: 7px; background: #0008; color: #fff; font-size: 12px; padding: 1px 8px; border-radius: 9px; }
  .ring { position: absolute; inset: 0; width: 100%; height: 100%; transform: rotate(-90deg); animation: spin 2.2s linear infinite; } .ring circle { fill: none; stroke: currentColor; stroke-width: 2.6; opacity: 0.22; } .ring .p { opacity: 1; stroke-dasharray: 119.4; stroke-linecap: round; transition: stroke-dashoffset 0.3s; } @keyframes spin { to { transform: rotate(270deg); } }
  .file { display: flex; align-items: center; gap: 11px; min-width: 230px; max-width: 100%; padding: 3px 0; }
  .dot { position: relative; width: 46px; height: 46px; border-radius: 50%; display: grid; place-items: center; flex: none; background: var(--knob, var(--acc)); color: var(--knob-ink, var(--acc-ink)); transition: transform 0.2s var(--ease); } .dot:active { transform: scale(0.92); } .dot.sq { border-radius: 14px; }
  .nm { display: -webkit-box; -webkit-line-clamp: 2; line-clamp: 2; -webkit-box-orient: vertical; overflow: hidden; font-weight: 600; line-height: 1.35; overflow-wrap: anywhere; } .sz { font-size: 0.85em; opacity: 0.78; display: flex; align-items: center; gap: 4px; flex-wrap: wrap; }
  .wave { flex: 1; display: flex; align-items: center; gap: 2px; height: 34px; min-width: 150px; } .wave i { flex: 1; min-width: 2px; border-radius: 2px; background: currentColor; opacity: 0.35; transition: opacity 0.15s; } .wave i.past { opacity: 1; }
  .t { font-size: 0.85em; opacity: 0.8; min-width: 38px; font-variant-numeric: tabular-nums; } .sm { width: 34px; height: 34px; color: inherit; opacity: 0.7; }
</style>
