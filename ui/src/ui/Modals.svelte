<script lang="ts">
  import { Check, Copy, Plus, Search, Trash2, X, Camera } from '@lucide/svelte'
  import { call } from '../lib/api'
  import { full, gist, hue } from '../lib/format'
  import { avatarFrom } from '../lib/media'
  import { act, chatAvatar, chatName, chats, fail, num, openChat, people, S, setting, stateSet, t, toast } from '../lib/store.svelte'
  import Avatar from './Avatar.svelte'
  import Modal from './Modal.svelte'
  const m = $derived(S.modal!)
  const close = () => (S.modal = null)
  let q = $state(''), sel = $state<string[]>([]), name = $state(''), about = $state(''), avatar = $state(''), busy = $state(false)
  let opts = $state(['', '']), multi = $state(false), anon = $state(false), when = $state('')
  let data = $state<any>(null), pick: HTMLInputElement | undefined = $state()
  $effect(() => {
    const k = S.modal
    q = ''; sel = []; about = ''; avatar = ''; opts = ['', '']; multi = anon = busy = false; data = null
    name = k?.kind === 'rename' ? k.name : ''
    if (k?.kind === 'link') { act('link.start').then((d) => (d ? (data = d) : close())); return () => void call('link.stop').catch(() => {}) }
    if (k?.kind === 'phrase') act('phrase').then((d) => (data = d))
    if (k?.kind === 'verify') act('safety', { user: k.user }).then((d) => (data = d))
    if (k?.kind === 'msginfo') act('message.info', { chat: k.chat, id: k.m.id }).then((d) => (data = d))
    if (k?.kind === 'sched') act('sched', { chat: k.chat }).then((d) => (data = d))
    if (k?.kind === 'when') { const d = new Date(Date.now() + 3600_000); d.setMinutes(0, 0, 0); when = new Date(+d - d.getTimezoneOffset() * 60_000).toISOString().slice(0, 16) }
  })
  const low = (s: string) => s.toLocaleLowerCase()
  const folks = $derived([...people.values()].filter((p) => !p.me && low(p.name).includes(low(q)) && !(m.kind === 'add' && chats.get(m.chat)?.members[p.id])).sort((a, b) => a.name.localeCompare(b.name)))
  const targets = $derived([...chats.values()].filter((c) => !c.left && !(c.kind === 'channel' && !['owner', 'admin'].includes(c.role ?? '')) && low(chatName(c)).includes(low(q))).sort((a, b) => +(b.kind === 'self') - +(a.kind === 'self') || b.ts - a.ts))
  const flip = (id: string) => (sel = sel.includes(id) ? sel.filter((x) => x !== id) : [...sel, id])
  async function create() {
    busy = true
    const id = await act('group.new', { kind: m.type, name, about, avatar, members: sel })
    busy = false
    if (!id) return
    chats.set(id, await call('chat', { chat: id }))
    S.tab = 'chats'; close(); openChat(id)
  }
  async function forward() {
    const l = m.msgs
    close()
    for (const chat of sel) for (const x of l) {
      const files = (x.files ?? []).map((f: any) => { const { st, ...r } = f; return r })
      await act('send', { chat, msg: { text: x.text ?? '', files, poll: x.poll, fwd: x.fwd ?? x.user, mentions: x.mentions } })
    }
    if (sel.length === 1) openChat(sel[0])
  }
</script>

{#snippet box(on: boolean)}<span class="cb" class:on>{#if on}<Check size={15} strokeWidth={3} />{/if}</span>{/snippet}
{#snippet search()}<label class="find"><Search size={17} /><input bind:value={q} placeholder={t('search')} aria-label={t('search')} dir="auto" /></label>{/snippet}
{#snippet choose()}{#each folks as p (p.id)}<button class="row" onclick={() => flip(p.id)} role="checkbox" aria-checked={sel.includes(p.id)}><Avatar id={p.id} name={p.name} src={p.avatar} size={40} on={p.on} /><b class="grow cut" dir="auto">{p.name}</b>{@render box(sel.includes(p.id))}</button>{:else}<div class="dim pad">{t('no_people')}</div>{/each}{/snippet}

{#if S.modal}
  {#if m.kind === 'new'}
    <Modal title={t(m.type === 'group' ? 'new_group' : m.type === 'channel' ? 'new_channel' : 'new_room')}>
      <p class="dim">{t(m.type === 'group' ? 'group_d' : m.type === 'channel' ? 'channel_d' : 'room_d')}</p>
      <div class="nm"><button class="pic" onclick={() => pick?.click()} aria-label={t('add_photo')}>{#if avatar}<img src={avatar} alt="" />{:else}<Camera size={22} />{/if}</button><input type="file" accept="image/*" hidden bind:this={pick} onchange={async (e) => { const f = e.currentTarget.files?.[0]; if (f) try { avatar = await avatarFrom(f) } catch (x) { fail(x) } }} /><input class="field" bind:value={name} maxlength="100" placeholder={t('group_name')} aria-label={t('group_name')} dir="auto" data-first /></div>
      <textarea class="field" rows="2" bind:value={about} placeholder={t('about')} aria-label={t('about')} dir="auto"></textarea>
      {#if m.type !== 'public'}<h3>{t('members')}{sel.length ? ` (${num(sel.length)})` : ''}</h3>{@render search()}{@render choose()}{/if}
      {#snippet foot()}<button class="btn" disabled={!name.trim() || busy} onclick={create}>{t('create')}</button>{/snippet}
    </Modal>
  {:else if m.kind === 'add'}
    <Modal title={t('add_members')}>{@render search()}{@render choose()}{#snippet foot()}<button class="btn" disabled={!sel.length} onclick={async () => { if (await act('group.add', { chat: m.chat, users: sel })) close() }}>{t('add_members')}</button>{/snippet}</Modal>
  {:else if m.kind === 'forward'}
    <Modal title={t(m.share ? 'send_to' : 'forward_to')}>{@render search()}{#each targets as c (c.id)}<button class="row" onclick={() => flip(c.id)} role="checkbox" aria-checked={sel.includes(c.id)}><Avatar id={c.kind === 'dm' ? c.peer : c.id} name={chatName(c)} src={chatAvatar(c)} kind={c.kind} size={40} /><b class="grow cut" dir="auto">{chatName(c)}</b>{@render box(sel.includes(c.id))}</button>{/each}{#snippet foot()}<button class="btn" disabled={!sel.length} onclick={forward}>{t(m.share ? 'send' : 'forward')}</button>{/snippet}</Modal>
  {:else if m.kind === 'confirm'}
    <Modal title={m.yes}><p>{m.text}</p>{#snippet foot()}<button class="btn plain" onclick={close}>{t('cancel')}</button><button class="btn" class:bad={m.bad} data-first onclick={() => { m.do(); close() }}>{m.yes}</button>{/snippet}</Modal>
  {:else if m.kind === 'delete'}
    <Modal title={t('del')}><div class="col">{#if m.all && chats.get(m.chat)?.kind !== 'self'}<button class="btn bad" onclick={() => { act('delete', { chat: m.chat, ids: m.ids, all: true }); close() }}>{t('del_all')}</button><button class="btn soft" onclick={() => { act('delete', { chat: m.chat, ids: m.ids }); close() }}>{t('del_me')}</button>{:else}<button class="btn bad" onclick={() => { act('delete', { chat: m.chat, ids: m.ids, all: chats.get(m.chat)?.kind === 'self' }); close() }}>{t(chats.get(m.chat)?.kind === 'self' ? 'del' : 'del_me')}</button>{/if}<button class="btn plain" onclick={close}>{t('cancel')}</button></div></Modal>
  {:else if m.kind === 'link'}
    <Modal title={t('add_device')}><p>{t('add_device_d')}</p><div class="code" dir="ltr" data-first tabindex="-1">{data?.code ?? '····-····'}</div><p class="dim small c">{t('code_valid')}</p>{#if data?.addrs?.length}<p class="dim small c">{t('or_address')}<br /><span dir="ltr">{data.addrs.join('   ')}</span></p>{/if}</Modal>
  {:else if m.kind === 'phrase'}
    <Modal title={t('phrase')} wide><p>{t('phrase_d')}</p>{#if data}<ol class="wd" dir="ltr">{#each data.split(' ') as w, i}<li style="animation-delay:{i * 18}ms">{w}</li>{/each}</ol>{/if}{#snippet foot()}<button class="btn plain" onclick={async () => { await navigator.clipboard.writeText(data); toast(t('copied')) }}><Copy size={17} />{t('copy')}</button><button class="btn" onclick={() => { setting({ phraseSeen: true }); close() }}>{t('done')}</button>{/snippet}</Modal>
  {:else if m.kind === 'verify'}
    {@const p = people.get(m.user)}
    <Modal title={t('verify')}><p>{t('verify_d', { n: p?.name })}</p><div class="safe" dir="ltr" style="--h:{hue(m.user)}">{#each (data ?? '').split(' ') as d}<span>{d}</span>{/each}</div>{#snippet foot()}{#if p?.verified}<button class="btn plain" onclick={() => { stateSet(`verified:${m.user}`, false); close() }}>{t('unverify')}</button>{:else}<button class="btn" onclick={() => { stateSet(`verified:${m.user}`, true); close() }}>{t('mark_verified')}</button>{/if}{/snippet}</Modal>
  {:else if m.kind === 'rename'}
    <Modal title={t('rename')}><input class="field" bind:value={name} maxlength="60" dir="auto" data-first aria-label={t('rename')} />{#snippet foot()}<button class="btn" disabled={!name.trim()} onclick={async () => { await act('device.rename', { dev: m.dev, name }); close() }}>{t('save')}</button>{/snippet}</Modal>
  {:else if m.kind === 'poll'}
    <Modal title={t('poll')}><input class="field" bind:value={name} maxlength="300" placeholder={t('poll_q')} aria-label={t('poll_q')} dir="auto" data-first />{#each opts as _, i}<div class="op"><input class="field" bind:value={opts[i]} maxlength="120" placeholder={t('poll_opt', { n: i + 1 })} aria-label={t('poll_opt', { n: i + 1 })} dir="auto" />{#if opts.length > 2}<button class="ico" onclick={() => (opts = opts.filter((_, k) => k !== i))} aria-label={t('remove')}><X size={17} /></button>{/if}</div>{/each}{#if opts.length < 12}<button class="btn plain" onclick={() => (opts = [...opts, ''])}><Plus size={17} />{t('add_opt')}</button>{/if}
      <button class="row" onclick={() => (multi = !multi)}><b class="grow">{t('multi')}</b><span class="sw" role="switch" aria-checked={multi} aria-label={t('multi')}></span></button><button class="row" onclick={() => (anon = !anon)}><b class="grow">{t('anon')}</b><span class="sw" role="switch" aria-checked={anon} aria-label={t('anon')}></span></button>
      {#snippet foot()}<button class="btn" disabled={!name.trim() || opts.filter((o) => o.trim()).length < 2} onclick={async () => { if (await act('send', { chat: m.chat, msg: { poll: { q: name.trim(), opts: opts.map((o) => o.trim()).filter(Boolean), multi, anon } } })) close() }}>{t('send')}</button>{/snippet}</Modal>
  {:else if m.kind === 'when'}
    <Modal title={t('schedule')}><input class="field" type="datetime-local" bind:value={when} data-first dir="ltr" aria-label={t('schedule')} />{#snippet foot()}<button class="btn" disabled={!when || +new Date(when) < Date.now()} onclick={() => { m.do(+new Date(when)); close() }}>{t('schedule')}</button>{/snippet}</Modal>
  {:else if m.kind === 'sched'}
    <Modal title={t('scheduled')}>{#each data ?? [] as x (x.id)}<div class="row"><span class="grow"><b class="small">{full(x.at)}</b><span class="cut dim" style="display:block" dir="auto">{gist(x.msg)}</span></span><button class="ico" aria-label={t('del')} onclick={async () => { await act('sched.del', { id: x.id }); data = data.filter((y: any) => y.id !== x.id); m.done?.(); if (!data.length) close() }}><Trash2 size={18} /></button></div>{/each}</Modal>
  {:else if m.kind === 'msginfo'}
    {@const c = chats.get(m.chat)}{@const all = c?.kind === 'dm' ? [c.peer] : Object.keys(c?.members ?? {}).filter((u) => u !== S.me)}{@const by = new Map((data ?? []).map((x: any) => [x.user, x]))}
    <Modal title={t('info')}><p class="dim">{full(m.m.ts)}</p>
      {#each [['read_by', (x: any) => x?.read], ['got_by', (x: any) => x?.got && !x.read], ['waiting', (x: any) => !x?.got]] as const as [k, f]}{@const l = all.filter((u) => f(by.get(u)))}{#if l.length}<h3>{t(k)}</h3>{#each l as u}<div class="row"><Avatar id={u} name={people.get(u)?.name} src={people.get(u)?.avatar} size={36} /><b dir="auto">{people.get(u)?.name ?? '…'}</b></div>{/each}{/if}{/each}</Modal>
  {/if}
{/if}

<style>
  .find { display: flex; align-items: center; gap: 9px; padding: 0 13px; height: 42px; border-radius: 13px; background: var(--hover); color: var(--dim); margin: 4px 0 8px; } .find input { flex: 1; border: 0; background: none; outline: none; color: var(--ink); min-width: 0; }
  .cb { width: 24px; height: 24px; border-radius: 50%; border: 2px solid var(--faint); display: grid; place-items: center; flex: none; transition: 0.15s; } .cb.on { background: var(--acc); border-color: var(--acc); color: var(--acc-ink); } h3 { font-size: 0.9em; color: var(--dim); margin: 14px 0 2px; } .pad { padding: 14px; } .field { margin-top: 10px; } .nm { display: flex; gap: 12px; align-items: center; } .pic { width: 54px; height: 54px; margin-top: 10px; border-radius: 17px; background: var(--acc-soft); color: var(--acc); display: grid; place-items: center; overflow: hidden; flex: none; } .pic img { width: 100%; height: 100%; object-fit: cover; } .col { display: grid; gap: 8px; } .op { display: flex; gap: 4px; align-items: end; }
  .code { font-size: 2.5em; font-weight: 750; letter-spacing: 0.1em; text-align: center; padding: 16px 0; margin: 16px 0 8px; border-radius: 18px; background: var(--acc-soft); color: var(--acc); user-select: text; outline: none; } .c { text-align: center; margin-top: 6px; line-height: 1.8; } .c span { user-select: text; font-weight: 600; }
  .wd { display: grid; grid-template-columns: repeat(auto-fill, minmax(116px, 1fr)); gap: 8px; padding: 0; margin-top: 16px; list-style: none; counter-reset: w; } .wd li { counter-increment: w; padding: 8px 12px; border-radius: 11px; background: var(--hover); font-weight: 600; user-select: text; animation: in 0.3s backwards; } .wd li::before { content: counter(w); color: var(--faint); font-weight: 500; margin-inline-end: 8px; font-size: 0.85em; } @keyframes in { from { opacity: 0; transform: translateY(6px); } }
  .safe { display: grid; grid-template-columns: repeat(4, 1fr); gap: 8px; margin-top: 16px; } .safe span { text-align: center; padding: 10px 0; border-radius: 11px; font: 600 1.1em ui-monospace, monospace; background: oklch(0.65 0.1 var(--h) / 0.16); }
</style>
