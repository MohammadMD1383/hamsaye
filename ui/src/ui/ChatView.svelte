<script lang="ts">
  import { tick, untrack } from 'svelte'
  import { fade, fly, scale, slide } from 'svelte/transition'
  import { ArrowDown, ArrowLeft, ArrowRight, Forward, Phone, Pin, Search, Trash2, Video, X, ChevronUp, ChevronDown, BadgeCheck, Upload } from '@lucide/svelte'
  import { call } from '../lib/api'
  import { canCall, startCall } from '../lib/call.svelte'
  import { ago, day, dayKey, gist, sysText } from '../lib/format'
  import { act, chatAvatar, chatName, closeChat, isRtl, nameOf, newer, num, older, openChat, people, reload, S, stateSet, t, typing, W, watching, type Chat, type Message } from '../lib/store.svelte'
  import Avatar from './Avatar.svelte'
  import Bubble from './Bubble.svelte'
  import Composer from './Composer.svelte'
  let { c }: { c: Chat } = $props()
  let box: HTMLElement | undefined = $state()
  let replyTo = $state<Message | null>(null), editing = $state<Message | null>(null)
  let near = $state(true), flash = $state('')
  let picked = $state<string[]>([])
  let find = $state<null | { q: string; l: Message[]; i: number }>(null)
  let pins = $state<Message[]>([]), pi = $state(0)
  let over = $state(false)
  let comp: any = $state()
  const p = $derived(c.kind === 'dm' ? people.get(c.peer) : null)
  const ty = $derived(Object.keys(typing.get(c.id) ?? {}))
  const on = $derived(Object.keys(c.members).filter((u) => u === S.me || people.get(u)?.on).length)
  const sub = $derived(ty.length ? (c.kind === 'dm' ? t('typing') : ty.length === 1 ? `${nameOf(ty[0])} ${t('typing')}` : t('typing_n', { n: ty.length })) : c.kind === 'self' ? t('saved_d') : p ? (p.status ? p.status : p.on ? t(p.on === 'on' ? 'online' : (p.on as any)) : p.seen ? t('last_seen', { t: ago(p.seen) }) : t('never_seen')) : `${t('member_n', { n: Object.keys(c.members).length })}, ${t('online_n', { n: on })}`)
  const pos = new Map<string, number>()

  const bottom = (smooth = false) => box?.scrollTo({ top: box.scrollHeight, behavior: smooth ? 'smooth' : 'auto' })
  async function toEnd() { if (!W.atEnd) { await reload(); await tick(); bottom() } else bottom(true) }
  let prev = '', len = 0
  // keep the view where the person is: stick to the end when they are there, otherwise do not move
  $effect.pre(() => {
    void W.list.length
    untrack(() => {
      if (!box) return
      const stick = near && W.atEnd && W.chat === prev
      if (stick && W.list.length > len) tick().then(() => bottom(W.list.length - len < 4))
      len = W.list.length
    })
  })
  $effect(() => {
    const id = c.id
    if (W.busy || !W.list.length || prev === id) return
    prev = id
    untrack(async () => {
      replyTo = editing = null; picked = []; find = null; near = true
      await tick()
      if (S.jump?.chat === id) return
      if (W.firstNew) document.getElementById('m-' + W.firstNew)?.scrollIntoView({ block: 'center' })
      else bottom()
      scrolled()
    })
  })
  $effect(() => {
    const j = S.jump
    if (!j || j.chat !== c.id || W.busy) return
    tick().then(() => { const e = document.getElementById('m-' + j.id); if (e) { e.scrollIntoView({ block: 'center', behavior: 'auto' }); flash = j.id; setTimeout(() => (flash = ''), 1600) } S.jump = null })
  })
  $effect(() => { void c.pins; const id = c.id; if (!c.pins) { pins = []; return } call('pinned', { chat: id }).then((l) => { if (id === c.id) { pins = l; pi = 0 } }).catch(() => {}) })
  let rt: any
  function readUp() {
    clearTimeout(rt)
    rt = setTimeout(() => {
      if (!box || !watching() || !c.unread) return
      const b = box.getBoundingClientRect().bottom
      let ts = 0
      for (let i = W.list.length - 1; i >= 0; i--) { const e = document.getElementById('m-' + W.list[i].id); if (e && e.getBoundingClientRect().top < b - 20) { ts = W.list[i].ts; break } }
      if (ts) call('read', { chat: c.id, upto: near && W.atEnd ? undefined : ts }).catch(() => {})
    }, 130)
  }
  $effect(() => { void c.unread; void W.list.length; readUp() })
  async function scrolled() {
    if (!box) return
    const end = box.scrollHeight - box.scrollTop - box.clientHeight
    near = end < 90
    readUp()
    if (box.scrollTop < 500 && !W.atStart && !W.busy) {
      const h = box.scrollHeight, y = box.scrollTop
      if (await older()) { await tick(); if (Math.abs(box.scrollTop - y) < 2) box.scrollTop = y + box.scrollHeight - h }
    } else if (end < 500 && !W.atEnd) newer()
  }
  async function jump(id: string) {
    const e = document.getElementById('m-' + id)
    if (e) { e.scrollIntoView({ block: 'center', behavior: 'smooth' }); flash = id; setTimeout(() => (flash = ''), 1700) } else openChat(c.id, id)
  }
  const pick = (m: Message) => (picked = picked.includes(m.id) ? picked.filter((x) => x !== m.id) : [...picked, m.id])
  let ft: any
  function search(q: string) { clearTimeout(ft); find!.q = q; ft = setTimeout(async () => { const l = q.trim() ? await call('search', { q, chat: c.id }) : []; if (find) { find.l = l; find.i = 0; if (l[0]) jump(l[0].id) } }, 200) }
  const step = (d: number) => { if (find?.l.length) { find.i = (find.i + d + find.l.length) % find.l.length; jump(find.l[find.i].id) } }
  const joined = (a?: Message, b?: Message) => !!a && !!b && a.kind === 'msg' && b.kind === 'msg' && a.user === b.user && Math.abs(b.ts - a.ts) < 300_000 && dayKey(a.ts) === dayKey(b.ts)
  const sel = $derived(W.list.filter((m) => picked.includes(m.id)))
  const Back = $derived(isRtl() ? ArrowRight : ArrowLeft)
  void pos; void stateSet; void act
</script>

<svelte:window onfocus={readUp} onkeydown={(e) => { if (e.key === 'Escape' && !S.modal && !S.menu && !S.viewer) { if (picked.length) picked = []; else if (find) find = null; else if (S.panel) S.panel = null; else closeChat() } if ((e.ctrlKey || e.metaKey) && e.code === 'KeyF') { e.preventDefault(); find ??= { q: '', l: [], i: 0 } } }} />

<section class="chat" role="region" aria-label={chatName(c)} ondragover={(e) => { if (e.dataTransfer?.types.includes('Files')) { e.preventDefault(); over = true } }} ondragleave={(e) => { if (!e.relatedTarget) over = false }} ondrop={(e) => { e.preventDefault(); over = false; if (e.dataTransfer?.files.length) comp?.take(e.dataTransfer.files) }}>
  <header>
    {#if picked.length}
      <div class="hd" in:fly={{ y: -10, duration: 160 }}><button class="ico" onclick={() => (picked = [])} aria-label={t('cancel')}><X size={21} /></button><b class="grow">{t('selected_n', { n: picked.length })}</b><button class="ico" onclick={() => { S.modal = { kind: 'forward', msgs: sel }; picked = [] }} aria-label={t('forward')}><Forward size={21} /></button><button class="ico" onclick={() => { S.modal = { kind: 'delete', ids: [...picked], chat: c.id, all: sel.every((m) => m.user === S.me) || c.role === 'owner' || c.role === 'admin' }; picked = [] }} aria-label={t('del')}><Trash2 size={21} /></button></div>
    {:else if find}
      <div class="hd" in:fly={{ y: -10, duration: 160 }}><Search size={19} /><!-- svelte-ignore a11y_autofocus --><input autofocus dir="auto" value={find.q} oninput={(e) => search(e.currentTarget.value)} onkeydown={(e) => { if (e.key === 'Enter') step(e.shiftKey ? -1 : 1) }} placeholder={t('search')} aria-label={t('search')} /><span class="dim small">{find.q ? (find.l.length ? `${num(find.i + 1)} / ${num(find.l.length)}` : t('nothing_found')) : ''}</span><button class="ico" onclick={() => step(1)} aria-label="↑"><ChevronUp size={20} /></button><button class="ico" onclick={() => step(-1)} aria-label="↓"><ChevronDown size={20} /></button><button class="ico" onclick={() => (find = null)} aria-label={t('close')}><X size={20} /></button></div>
    {:else}
      <div class="hd">
        {#if S.narrow}<button class="ico" onclick={closeChat} aria-label={t('back')}><Back size={22} /></button>{/if}
        <button class="ttl grow" onclick={() => c.kind !== 'self' && (S.panel = S.panel === 'info' ? null : 'info')}><Avatar id={c.kind === 'dm' ? c.peer : c.id} name={chatName(c)} src={chatAvatar(c)} kind={c.kind} size={42} on={p?.on} /><span class="grow"><b class="cut nm" dir="auto">{chatName(c)}{#if p?.verified}<BadgeCheck size={16} />{/if}</b><span class="cut small sb" class:ty={ty.length} dir="auto">{sub}{#if ty.length}<i class="dots"><i></i><i></i><i></i></i>{/if}</span></span></button>
        {#if p && canCall}<button class="ico" onclick={() => startCall(c.peer, false)} aria-label={t('call')} disabled={!p.on}><Phone size={20} /></button><button class="ico" onclick={() => startCall(c.peer, true)} aria-label={t('vcall')} disabled={!p.on}><Video size={22} /></button>{/if}
        <button class="ico" onclick={() => (find = { q: '', l: [], i: 0 })} aria-label={t('search')}><Search size={20} /></button>
      </div>
    {/if}
  </header>
  {#if pins.length}
    <button class="pin" transition:slide={{ duration: 180 }} onclick={() => { jump(pins[pi].id); pi = (pi + 1) % pins.length }}><span class="ps">{#each pins.slice(0, 5) as _, i}<i class:on={i === pi}></i>{/each}</span><Pin size={17} /><span class="grow"><b class="small">{t('pinned')}</b>{#key pi}<span class="cut" style="display:block" dir="auto" in:fly={{ y: 9, duration: 180 }}>{gist(pins[pi])}</span>{/key}</span></button>
  {/if}
  <div class="scroll list" class:pat={S.settings.wallpaper !== false} bind:this={box} onscroll={scrolled}>
    <div class="in">
      {#each W.list as m, i (m.id)}
        {#if i === 0 || dayKey(W.list[i - 1].ts) !== dayKey(m.ts)}<div class="date"><span>{day(m.ts)}</span></div>{/if}
        {#if m.id === W.firstNew}<div class="new"><span>{t('new_msgs')}</span></div>{/if}
        {#if m.kind === 'sys'}<div class="sys" id="m-{m.id}"><span>{sysText(m)}</span></div>
        {:else}<Bubble {m} {c} first={!joined(W.list[i - 1], m)} last={!joined(m, W.list[i + 1])} picking={picked.length > 0} picked={picked.includes(m.id)} flash={flash === m.id} reply={(x) => { editing = null; replyTo = x }} edit={(x) => { replyTo = null; editing = x }} {pick} {jump} />{/if}
      {:else}{#if !W.busy}<div class="empty hello" in:scale={{ start: 0.9, duration: 260 }}><Avatar id={c.kind === 'dm' ? c.peer : c.id} name={chatName(c)} src={chatAvatar(c)} kind={c.kind} size={84} /><b>{chatName(c)}</b>{#if c.kind === 'dm'}<button class="btn soft" onclick={() => call('send', { chat: c.id, msg: { text: '👋' } })}>👋</button>{:else if c.kind === 'self'}<span>{t('saved_d')}</span>{/if}</div>{/if}{/each}
    </div>
  </div>
  {#if !near || !W.atEnd}<button class="down" onclick={toEnd} aria-label="↓" transition:scale={{ start: 0.5, duration: 180 }}><ArrowDown size={21} />{#if c.unread}<em class="badge">{num(c.unread)}</em>{/if}</button>{/if}
  {#key c.id}<Composer bind:this={comp} {c} bind:replyTo bind:editing sent={toEnd} />{/key}
  {#if over}<div class="drop" transition:fade={{ duration: 120 }}><Upload size={44} /><b>{t('drop_here')}</b></div>{/if}
</section>

<style>
  .chat { position: relative; display: flex; flex-direction: column; height: 100%; min-width: 0; background: var(--bg); }
  header { background: var(--side); border-bottom: 1px solid var(--line); padding-top: env(safe-area-inset-top); z-index: 5; } .hd { display: flex; align-items: center; gap: 4px; height: 64px; padding: 0 10px; } .hd > :global(svg) { margin-inline: 10px; color: var(--dim); } .hd input { flex: 1; min-width: 0; border: 0; background: none; outline: none; }
  .ttl { display: flex; align-items: center; gap: 12px; padding: 5px 8px; border-radius: 14px; } .ttl .nm { display: flex; align-items: center; gap: 5px; font-weight: 660; line-height: 1.35; } .nm :global(svg) { color: var(--acc); } .sb { display: block; color: var(--dim); } .sb.ty { color: var(--acc); }
  .dots { display: inline-flex; gap: 3px; margin-inline-start: 5px; } .dots i { width: 4px; height: 4px; border-radius: 50%; background: currentColor; animation: hop 1s infinite; } .dots i:nth-child(2) { animation-delay: 0.14s; } .dots i:nth-child(3) { animation-delay: 0.28s; } @keyframes hop { 30% { transform: translateY(-4px); } 60% { transform: none; } }
  .pin { display: flex; align-items: center; gap: 11px; padding: 6px 16px; background: var(--side); border-bottom: 1px solid var(--line); font-size: 0.94em; line-height: 1.4; } .pin b { color: var(--acc); } .pin > :global(svg) { color: var(--acc); flex: none; } .ps { display: flex; flex-direction: column; gap: 2px; align-self: stretch; width: 3px; } .ps i { flex: 1; background: var(--line); border-radius: 2px; transition: background 0.2s; } .ps i.on { background: var(--acc); }
  .list { flex: 1; position: relative; overflow-x: hidden; } .in { width: min(860px, 100%); min-height: 100%; margin: 0 auto; padding: 12px 16px 14px; display: flex; flex-direction: column; justify-content: flex-end; }
  .chat:has(.pat)::before { content: ''; position: absolute; inset: 0; background: var(--ink); opacity: var(--pat); pointer-events: none; -webkit-mask: url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='120' height='120' fill='none' stroke='%23000' stroke-width='1.6'%3E%3Cpath d='M60 18 72 31h17v17l13 12-13 12v17H72l-12 13-12-13H31V72L18 60l13-12V31h17zM60 0v18M60 102v18M0 60h18M102 60h18M31 31 0 0M89 31l31-31M31 89 0 120M89 89l31 31M60 36l7 17 17 7-17 7-7 17-7-17-17-7 17-7z'/%3E%3C/svg%3E") 0 0/120px; mask: url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='120' height='120' fill='none' stroke='%23000' stroke-width='1.6'%3E%3Cpath d='M60 18 72 31h17v17l13 12-13 12v17H72l-12 13-12-13H31V72L18 60l13-12V31h17zM60 0v18M60 102v18M0 60h18M102 60h18M31 31 0 0M89 31l31-31M31 89 0 120M89 89l31 31M60 36l7 17 17 7-17 7-7 17-7-17-17-7 17-7z'/%3E%3C/svg%3E") 0 0/120px; }
  .date, .sys { display: flex; justify-content: center; padding: 7px 0; } .date { position: sticky; top: 4px; z-index: 2; pointer-events: none; } .date span, .sys span { padding: 3px 13px; border-radius: 13px; background: color-mix(in srgb, var(--side) 88%, transparent); color: var(--dim); font-size: 0.85em; font-weight: 550; text-align: center; box-shadow: 0 1px 2px #0a2a3014; }
  .new { display: flex; align-items: center; gap: 12px; padding: 9px 0; color: var(--acc); font-weight: 620; font-size: 0.88em; } .new::before, .new::after { content: ''; flex: 1; height: 1.5px; background: color-mix(in srgb, var(--acc) 40%, transparent); }
  .down { position: absolute; z-index: 4; inset-inline-end: 22px; bottom: 92px; width: 46px; height: 46px; border-radius: 16px; background: var(--raise); box-shadow: var(--shadow); display: grid; place-items: center; color: var(--dim); } .down .badge { position: absolute; top: -9px; font-style: normal; }
  .hello { flex: 1; gap: 12px; } .hello .btn { font-size: 26px; padding: 6px 24px; }
  .drop { position: absolute; inset: 14px; z-index: 30; border-radius: 26px; border: 3px dashed var(--acc); background: color-mix(in srgb, var(--side) 92%, transparent); color: var(--acc); display: grid; place-content: center; justify-items: center; gap: 12px; font-size: 1.2em; pointer-events: none; }
</style>
