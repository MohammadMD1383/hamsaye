<script lang="ts">
  import { tick, untrack } from 'svelte'
  import { fly, scale, slide, fade } from 'svelte/transition'
  import { ArrowUp, BellOff, ChartBar, Check, Clock, File as FileI, Image, Mic, Paperclip, Pencil, CornerUpLeft, Smile, Trash2, X } from '@lucide/svelte'
  import { call, fileUrl, upload } from '../lib/api'
  import { dur, full, gist, bytes } from '../lib/format'
  import { describe, Recorder, send as put } from '../lib/media'
  import { act, chats, fail, isRtl, nameOf, onDropped, people, S, t, W, type Chat, type FileRef, type Message } from '../lib/store.svelte'
  import Avatar from './Avatar.svelte'
  import Emoji from './Emoji.svelte'
  let { c, replyTo = $bindable(), editing = $bindable(), sent }: { c: Chat; replyTo: Message | null; editing: Message | null; sent: () => void } = $props()
  // svelte-ignore state_referenced_locally
  let text = $state(c.draft ?? '')
  let el: HTMLTextAreaElement | undefined = $state()
  let emoji = $state(false)
  let files = $state<{ f: FileRef | null; url: string; name: string; size: number; mime: string; p: number }[]>([])
  let asFile = $state(false)
  let input: HTMLInputElement | undefined = $state()
  let rec = $state<{ r: Recorder; s: number; l: number[] } | null>(null)
  let men = $state<{ q: string; i: number } | null>(null)
  let mentions: Record<string, string> = {}
  let sched = $state<any[]>([])
  let before = ''
  const admin = $derived(c.role === 'owner' || c.role === 'admin')
  const locked = $derived(c.left ? t('not_member') : c.kind === 'channel' && !admin ? t('only_admins') : '')
  const members = $derived(c.kind === 'dm' || c.kind === 'self' ? [] : Object.keys(c.members).filter((u) => u !== S.me).map((u) => ({ id: u, name: people.get(u)?.name ?? '' })).filter((p) => p.name))
  const matches = $derived(men ? [...(men.q === '' || 'all'.startsWith(men.q.toLowerCase()) ? [{ id: 'all', name: 'all' }] : []), ...members.filter((p) => p.name.toLowerCase().includes(men!.q.toLowerCase()))].slice(0, 6) : [])
  const busy = $derived(files.some((f) => !f.f))

  const loadSched = async () => (sched = (await act('sched', { chat: c.id })) ?? [])
  $effect(() => { untrack(() => { loadSched(); if (!S.narrow) el?.focus(); onDropped(adopt) }) })
  $effect(() => { if (editing) untrack(() => { before = text; text = editing!.text ?? ''; files = []; tick().then(() => { el?.focus(); el?.setSelectionRange(text.length, text.length) }) }) })
  $effect(() => { if (replyTo) el?.focus() })
  $effect(() => { void text; if (el) { el.style.height = '0'; el.style.height = Math.min(el.scrollHeight, innerHeight * 0.34) + 'px' } })

  let dt: any, last = 0
  function typed() {
    if (editing) return
    clearTimeout(dt)
    dt = setTimeout(() => call('draft', { chat: c.id, text }).then(() => { const x = chats.get(c.id); if (x) chats.set(c.id, { ...x, draft: text.trim() ? text : undefined }) }).catch(() => {}), 400)
    if (text && Date.now() - last > 3500) { last = Date.now(); call('typing', { chat: c.id }).catch(() => {}) }
    const at = el!.selectionStart
    const m = /(?:^|\s)@([^\s@]{0,30})$/.exec(text.slice(0, at))
    men = m && members.length ? { q: m[1], i: 0 } : null
  }
  function mention(p: { id: string; name: string }) {
    const at = el!.selectionStart
    const s = text.slice(0, at).replace(/@[^\s@]*$/, `@${p.name} `)
    mentions[p.name] = p.id
    text = s + text.slice(at)
    men = null
    tick().then(() => (el!.focus(), el!.setSelectionRange(s.length, s.length)))
  }
  function wrap(m: string) {
    const [a, b] = [el!.selectionStart, el!.selectionEnd]
    text = text.slice(0, a) + m + text.slice(a, b) + m + text.slice(b)
    tick().then(() => (el!.focus(), el!.setSelectionRange(a + m.length, b + m.length)))
  }
  function key(e: KeyboardEvent) {
    if (e.isComposing) return
    if (men && matches.length) {
      if (e.key === 'ArrowDown' || e.key === 'ArrowUp') { e.preventDefault(); men.i = (men.i + (e.key === 'ArrowDown' ? 1 : -1) + matches.length) % matches.length; return }
      if (e.key === 'Enter' || e.key === 'Tab') { e.preventDefault(); return mention(matches[men.i]) }
      if (e.key === 'Escape') { men = null; e.stopPropagation(); return }
    }
    if ((e.ctrlKey || e.metaKey) && !e.shiftKey) { const w = ({ KeyB: '**', KeyI: '_', KeyE: '`' } as any)[e.code]; if (w) { e.preventDefault(); return wrap(w) } }
    if (e.key === 'Enter' && !e.shiftKey && !S.narrow && (S.settings.sendEnter !== false || e.ctrlKey || e.metaKey)) { e.preventDefault(); return void go() }
    if (e.key === 'Escape' && (editing || replyTo || files.length)) { e.stopPropagation(); return cancel() }
    if (e.key === 'ArrowUp' && !text && !editing) { const m = W.list.findLast((x) => x.user === S.me && x.kind === 'msg' && x.text && !x.poll && !x.call); if (m) { e.preventDefault(); editing = m } }
  }
  function cancel() {
    if (editing) { editing = null; text = before; before = '' }
    else if (files.length) { files.forEach((f) => f.url.startsWith('blob:') && URL.revokeObjectURL(f.url)); files = [] }
    else replyTo = null
  }
  async function go(o: { at?: number; silent?: boolean } = {}) {
    const s = text.trimEnd()
    if (busy) return
    const ids = [...new Set(Object.entries(mentions).filter(([n]) => s.includes('@' + n)).map(([, i]) => i))]
    if (editing) {
      if (!s.trim()) return
      const m = editing
      editing = null; text = before; before = ''
      return void act('edit', { chat: c.id, id: m.id, text: s, mentions: ids })
    }
    if (!s.trim() && !files.length) return
    const refs = files.map((f) => { const r = { ...f.f! }; delete r.st; if (asFile) { delete r.w; delete r.h } return r })
    const msg = { text: s, reply: replyTo?.id, files: refs, mentions: ids, silent: o.silent }
    const keep = { text, files, replyTo }
    text = ''; files = []; replyTo = null; emoji = false; asFile = false
    clearTimeout(dt)
    try {
      await call('send', { chat: c.id, msg, at: o.at })
      const x = chats.get(c.id); if (x) chats.set(c.id, { ...x, draft: undefined })
      mentions = {}
      if (o.at) loadSched(); else sent()
    } catch (e) { ({ text, files, replyTo } = keep); fail(e) }
    if (!S.narrow) el?.focus()
  }
  export function take(l: Iterable<File>) {
    for (const f of l) {
      const i = files.length
      files.push({ f: null, url: URL.createObjectURL(f), name: f.name, size: f.size, mime: f.type, p: 0 })
      const u = files[i].url
      put(f, (p) => { const x = files.find((y) => y.url === u); if (x) x.p = p }).then((r) => { const x = files.find((y) => y.url === u); if (x) x.f = r }, (e) => { fail(e); files = files.filter((y) => y.url !== u) })
    }
    el?.focus()
  }
  /** Files the desktop shell already registered from their own place on disk. */
  async function adopt(l: FileRef[]) {
    for (const r of l) files.push({ f: { ...r, ...(await describe(fileUrl(r.root), r.mime)) }, url: fileUrl(r.root), name: r.name, size: r.size, mime: r.mime, p: 1 })
    el?.focus()
  }
  async function choose(kind: string) {
    if (S.canPick) { const l = await act('file.pick'); if (l?.length) adopt(l); return }
    input!.accept = kind === 'media' ? 'image/*,video/*' : ''
    input!.click()
  }
  function attach(e: MouseEvent) {
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect()
    S.menu = { x: isRtl() ? r.right : r.left, y: r.top - 6, items: [
      { icon: Image, label: t('photo_video'), do: () => choose('media') }, { icon: FileI, label: t('file'), do: () => choose('') },
      c.kind !== 'self' && { icon: ChartBar, label: t('poll'), do: () => (S.modal = { kind: 'poll', chat: c.id }) },
    ] }
  }
  function more(e: MouseEvent) {
    e.preventDefault()
    if (editing || (!text.trim() && !files.length)) return
    S.menu = { x: e.clientX, y: e.clientY - 6, items: [{ icon: Clock, label: t('schedule'), do: () => (S.modal = { kind: 'when', do: (at: number) => go({ at }) }) }, c.kind !== 'self' && { icon: BellOff, label: t('schedule_silent'), do: () => go({ silent: true }) }] }
  }
  let hold: any
  async function record() {
    try {
      const r = new Recorder()
      rec = { r, s: 0, l: [] }
      await r.start((l, s) => { if (rec) { rec.s = s; rec.l = [...rec.l, l].slice(-60) } })
    } catch { rec = null; fail(new Error('mic')) }
  }
  async function stop(ok: boolean) {
    const r = rec
    rec = null
    if (!r) return
    try {
      const o = r.r.stop()
      if (!ok || o.dur < 0.6) return
      const f = await upload(o.blob, `voice-${Date.now()}.wav`, 'audio/wav')
      await call('send', { chat: c.id, msg: { files: [{ ...f, dur: o.dur, wave: o.wave, voice: true }], reply: replyTo?.id } })
      replyTo = null
      sent()
    } catch (e) { fail(e) }
  }
</script>

<div class="wrap">
  {#if locked}<div class="lock">{locked}</div>
  {:else}
    {#if men && matches.length}
      <div class="pop" transition:fly={{ y: 10, duration: 150 }}>{#each matches as p, i (p.id)}<button class="row" class:hi={i === men.i} onpointerdown={(e) => { e.preventDefault(); mention(p) }}>{#if p.id === 'all'}<span class="at">@</span>{:else}<Avatar id={p.id} name={p.name} src={people.get(p.id)?.avatar} size={32} />{/if}<b dir="auto">{p.id === 'all' ? '@all' : p.name}</b></button>{/each}</div>
    {/if}
    {#if emoji}<button class="shade" onclick={() => (emoji = false)} aria-label={t('close')}></button><div class="pop em" transition:scale={{ start: 0.9, duration: 170 }}><Emoji pick={(e) => { const a = el!.selectionStart; text = text.slice(0, a) + e + text.slice(el!.selectionEnd); typed(); tick().then(() => el!.setSelectionRange(a + e.length, a + e.length)) }} /></div>{/if}
    {#if sched.length}<button class="sch" onclick={() => (S.modal = { kind: 'sched', chat: c.id, done: loadSched })} transition:slide={{ duration: 160 }}><Clock size={15} />{t('scheduled')}: {full(sched[0].at)}{sched.length > 1 ? ` +${sched.length - 1}` : ''}</button>{/if}
    {#if editing || replyTo}
      <div class="ctx" transition:slide={{ duration: 170 }}>{#if editing}<Pencil size={19} />{:else}<CornerUpLeft size={19} />{/if}<span class="grow"><b class="cut" style="display:block">{editing ? t('editing') : t('replying', { n: nameOf(replyTo!.user) })}</b><span class="cut dim" style="display:block" dir="auto">{gist(editing ?? replyTo)}</span></span><button class="ico" onclick={cancel} aria-label={t('cancel')}><X size={18} /></button></div>
    {/if}
    {#if files.length}
      <div class="files" transition:slide={{ duration: 190 }}>
        <div class="fl">
          {#each files as f, i (f.url)}
            <div class="f" in:scale={{ start: 0.7, duration: 220 }} out:fade={{ duration: 90 }}>
              {#if f.mime.startsWith('image/') && !asFile}<img src={f.url} alt={f.name} />{:else}<span class="fi"><FileI size={22} /><small class="cut">{f.name}</small><small class="dim">{bytes(f.size)}</small></span>{/if}
              {#if !f.f}<span class="pr"><i style="width:{f.p * 100}%"></i></span>{/if}
              <button class="rm" onclick={() => (files = files.filter((_, k) => k !== i))} aria-label={t('remove')}><X size={14} /></button>
            </div>
          {/each}
        </div>
        {#if files.some((f) => /^(image|video)/.test(f.mime))}<label class="af"><button class="sw" role="switch" aria-checked={asFile} onclick={() => (asFile = !asFile)} aria-label={t('as_file')}></button>{t('as_file')}</label>{/if}
      </div>
    {/if}
    <div class="bar">
      {#if rec}
        <button class="ico" onclick={() => stop(false)} aria-label={t('cancel')}><Trash2 size={21} /></button>
        <div class="recw" in:fade={{ duration: 150 }}><i class="red"></i><b>{dur(rec.s)}</b><span class="lv" dir="ltr">{#each rec.l as l}<i style="height:{8 + l * 92}%"></i>{/each}</span></div>
      {:else}
        <button class="ico" onclick={attach} aria-label={t('attach')} disabled={!!editing}><Paperclip size={22} /></button>
        <textarea bind:this={el} bind:value={text} oninput={typed} onkeydown={key} rows="1" dir="auto" placeholder={files.length ? t('caption') : t('write')} aria-label={t('write')} onpaste={(e) => { const f = [...(e.clipboardData?.files ?? [])]; if (f.length) { e.preventDefault(); take(f.map((x) => (x.name === 'image.png' ? new File([x], `image-${new Date().toISOString().slice(0, 19).replace(/[:T]/g, '-')}.png`, { type: x.type }) : x))) } }}></textarea>
        <button class="ico" class:on={emoji} onclick={() => (emoji = !emoji)} aria-label={t('emoji')}><Smile size={22} /></button>
      {/if}
      {#if text.trim() || files.length || editing || rec}
        <button class="go" onclick={() => (rec ? stop(true) : go())} oncontextmenu={more} onpointerdown={(e) => { if (e.pointerType !== 'mouse') hold = setTimeout(() => more(e as any), 480) }} onpointerup={() => clearTimeout(hold)} disabled={busy} aria-label={t('send')} in:scale={{ start: 0.4, duration: 220 }}>{#if editing}<Check size={22} />{:else}<ArrowUp size={23} strokeWidth={2.5} />{/if}</button>
      {:else}<button class="go mic" onclick={record} aria-label={t('voice')} in:scale={{ start: 0.4, duration: 220 }}><Mic size={22} /></button>{/if}
    </div>
    <input type="file" multiple hidden bind:this={input} onchange={(e) => { take(e.currentTarget.files ?? []); e.currentTarget.value = '' }} />
  {/if}
</div>

<style>
  .wrap { position: relative; margin: 0 auto 12px; width: min(820px, calc(100% - 24px)); background: var(--surface); border-radius: 21px; box-shadow: 0 3px 18px #0a2a3018, 0 0 0 1px color-mix(in srgb, var(--line) 70%, transparent); margin-bottom: calc(12px + env(safe-area-inset-bottom)); }
  .bar { display: flex; align-items: flex-end; gap: 2px; padding: 5px; } .bar .ico { width: 44px; height: 44px; border-radius: 15px; }
  textarea { flex: 1; min-width: 0; border: 0; background: none; resize: none; padding: 10.5px 4px; line-height: 23px; min-height: 44px; outline: none; } textarea::placeholder { color: var(--faint); }
  .go { width: 44px; height: 44px; border-radius: 16px; background: var(--acc); color: var(--acc-ink); display: grid; place-items: center; flex: none; margin-inline-start: 3px; transition: filter 0.15s, transform 0.2s var(--ease); } .go:hover { filter: brightness(1.1); } .go:active { transform: scale(0.88); } .go.mic { background: var(--acc-soft); color: var(--acc); }
  .lock { text-align: center; padding: 15px; color: var(--dim); }
  .ctx { display: flex; align-items: center; gap: 12px; padding: 8px 8px 4px 16px; padding-inline: 16px 8px; color: var(--acc); font-size: 0.94em; }
  .files { padding: 12px 12px 4px; } .fl { display: flex; gap: 9px; overflow-x: auto; padding: 4px 4px 6px; } .f { position: relative; width: 98px; height: 98px; flex: none; border-radius: 14px; background: var(--hover); } .f img { width: 100%; height: 100%; object-fit: cover; border-radius: inherit; } .fi { display: grid; justify-items: center; align-content: center; height: 100%; padding: 8px; gap: 2px; color: var(--acc); } .fi small { max-width: 100%; font-size: 11.5px; color: var(--ink); } .rm { position: absolute; inset-block-start: -5px; inset-inline-end: -5px; width: 23px; height: 23px; border-radius: 50%; background: var(--ink); color: var(--side); display: grid; place-items: center; } .pr { position: absolute; inset: auto 8px 8px; height: 5px; border-radius: 3px; background: #0006; overflow: hidden; } .pr i { display: block; height: 100%; background: var(--sun); transition: width 0.2s; } .af { display: flex; align-items: center; gap: 10px; padding: 4px 4px 2px; font-size: 0.92em; color: var(--dim); }
  .recw { flex: 1; display: flex; align-items: center; gap: 11px; height: 44px; min-width: 0; } .red { width: 11px; height: 11px; border-radius: 50%; background: var(--bad); animation: bl 1s infinite alternate; } @keyframes bl { to { opacity: 0.25; } } .lv { flex: 1; display: flex; align-items: center; justify-content: flex-end; gap: 2px; height: 28px; overflow: hidden; } .lv i { width: 3px; flex: none; border-radius: 2px; background: var(--acc); }
  .pop { position: absolute; z-index: 21; inset-block-end: calc(100% + 8px); inset-inline-start: 0; background: var(--raise); border-radius: 18px; box-shadow: var(--shadow); padding: 6px; min-width: 240px; } .pop.em { inset-inline: auto 0; padding: 8px; transform-origin: bottom right; } .hi { background: var(--hover); } .at { width: 32px; height: 32px; border-radius: 50%; background: var(--sun); color: var(--sun-ink); display: grid; place-items: center; font-weight: 700; } .shade { position: fixed; inset: 0; z-index: 20; }
  .sch { display: flex; align-items: center; gap: 8px; width: 100%; padding: 9px 16px 3px; font-size: 0.88em; color: var(--acc); font-weight: 550; }
</style>
