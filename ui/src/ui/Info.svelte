<script lang="ts">
  import { Ban, BadgeCheck, Bell, BellOff, Camera, Crown, LogOut, MessageCircle, Pencil, Shield, ShieldOff, Timer, UserMinus, UserPlus, X } from '@lucide/svelte'
  import { fade } from 'svelte/transition'
  import { call, fileUrl } from '../lib/api'
  import { ago, brief, ttlName } from '../lib/format'
  import { avatarFrom } from '../lib/media'
  import { act, chatAvatar, chatName, dm, fail, fileSt, muted, openChat, people, S, stateSet, t, type Chat, type Message } from '../lib/store.svelte'
  import Avatar from './Avatar.svelte'
  import Media from './Media.svelte'
  let { c }: { c: Chat } = $props()
  const p = $derived(c.kind === 'dm' ? people.get(c.peer) : null)
  const admin = $derived(!c.left && (c.role === 'owner' || c.role === 'admin'))
  let tab = $state('media'), list = $state<Message[]>([])
  let edit = $state(false), name = $state(''), about = $state('')
  let pick: HTMLInputElement | undefined = $state()
  $effect(() => { const [k, id] = [tab, c.id]; void c.ts; call('media', { chat: id, kind: k }).then((l) => { if (k === tab && id === c.id) list = l }).catch(() => {}) })
  const rank: any = { owner: 0, admin: 1, member: 2 }
  const mem = $derived(Object.entries(c.members).sort((a, b) => rank[a[1]] - rank[b[1]] || +!!people.get(b[0])?.on - +!!people.get(a[0])?.on || (people.get(a[0])?.name ?? '').localeCompare(people.get(b[0])?.name ?? '')))
  const pics = $derived(list.flatMap((m) => (m.files ?? []).filter((f) => /^(image|video)/.test(f.mime))))
  const links = $derived(list.flatMap((m) => [...(m.text ?? '').matchAll(/https?:\/\/[^\s<>"']+/g)].map((x) => ({ u: x[0], m }))))
  function member(e: MouseEvent, u: string, role: string) {
    e.preventDefault()
    if (u === S.me) return
    S.menu = { x: e.clientX, y: e.clientY, items: [
      { icon: MessageCircle, label: t('message'), do: () => dm(u) },
      c.role === 'owner' && role === 'member' && { icon: Shield, label: t('make_admin'), do: () => act('group.role', { chat: c.id, user: u, role: 'admin' }) },
      c.role === 'owner' && role === 'admin' && { icon: ShieldOff, label: t('unadmin'), do: () => act('group.role', { chat: c.id, user: u, role: 'member' }) },
      c.role === 'owner' && { icon: Crown, label: t('make_owner'), do: () => act('group.role', { chat: c.id, user: u, role: 'owner' }) },
      admin && role !== 'owner' && { icon: UserMinus, bad: true, label: t('remove'), do: () => act('group.remove', { chat: c.id, user: u }) },
    ] }
  }
  function ttl(e: MouseEvent) {
    S.menu = { x: e.clientX, y: e.clientY, items: [0, 3600, 86400, 604800, 2592000].map((s) => ({ label: s ? ttlName(s) : t('off'), do: () => act('group.set', { chat: c.id, ttl: s }) })) }
  }
</script>

<aside>
  <header><b>{t('info')}</b><button class="ico" onclick={() => (S.panel = null)} aria-label={t('close')}><X size={20} /></button></header>
  <div class="scroll bd">
    <div class="top">
      <button class="av" onclick={() => admin && pick?.click()} disabled={!admin} aria-label={t('add_photo')}><Avatar id={c.kind === 'dm' ? c.peer : c.id} name={chatName(c)} src={chatAvatar(c)} kind={c.kind} size={104} />{#if admin}<span class="cam"><Camera size={17} /></span>{/if}</button>
      <input type="file" accept="image/*" hidden bind:this={pick} onchange={async (e) => { const f = e.currentTarget.files?.[0]; if (f) try { act('group.set', { chat: c.id, avatar: await avatarFrom(f) }) } catch (x) { fail(x) } }} />
      {#if edit}
        <input class="field" bind:value={name} dir="auto" maxlength="100" aria-label={t('group_name')} /><textarea class="field" rows="3" bind:value={about} dir="auto" placeholder={t('about')} aria-label={t('about')}></textarea>
        <div class="two"><button class="btn plain" onclick={() => (edit = false)}>{t('cancel')}</button><button class="btn" disabled={!name.trim()} onclick={async () => { if (await act('group.set', { chat: c.id, name, about })) edit = false }}>{t('save')}</button></div>
      {:else}
        <h2 dir="auto">{chatName(c)}{#if p?.verified}<BadgeCheck size={19} />{/if}</h2>
        <span class="dim">{p ? (p.on ? t(p.on === 'on' ? 'online' : (p.on as any)) : p.seen ? t('last_seen', { t: ago(p.seen) }) : t('never_seen')) : t('member_n', { n: mem.length })}</span>
        {#if p?.status}<p class="ab" dir="auto">{p.status}</p>{/if}{#if p?.about || c.about}<p class="ab" dir="auto">{p?.about || c.about}</p>{/if}
      {/if}
    </div>
    <div class="acts">
      <button class="row" onclick={() => stateSet(`mute:${c.id}`, !muted(c))}>{#if muted(c)}<BellOff size={20} />{:else}<Bell size={20} />{/if}<span class="grow">{t('notifications')}</span><span class="sw" role="switch" aria-checked={!muted(c)} aria-label={t('notifications')}></span></button>
      {#if admin && !edit}<button class="row" onclick={() => { name = c.name; about = c.about; edit = true }}><Pencil size={20} /><span>{t('edit')}</span></button>{/if}
      {#if c.kind === 'dm' || admin}<button class="row" onclick={ttl}><Timer size={20} /><span class="grow">{t('ttl')}</span><span class="dim">{c.ttl ? ttlName(c.ttl) : t('off')}</span></button>{/if}
      {#if p}<button class="row" onclick={() => (S.modal = { kind: 'verify', user: c.peer })}><BadgeCheck size={20} /><span class="grow">{t('verify')}</span>{#if p.verified}<span class="dim">{t('verified')}</span>{/if}</button>
        <button class="row bad" onclick={() => stateSet(`block:${c.peer}`, !p.blocked)}><Ban size={20} /><span>{t(p.blocked ? 'unblock' : 'block')}</span></button>{/if}
      {#if c.kind !== 'dm' && !c.left}<button class="row bad" onclick={() => (S.modal = { kind: 'confirm', text: t('leave_q', { n: c.name }), yes: t('leave'), bad: true, do: () => act('group.leave', { chat: c.id }) })}><LogOut size={20} /><span>{t('leave')}</span></button>{/if}
    </div>
    {#if c.kind !== 'dm'}
      <h3>{t('members')}</h3>
      {#if admin}<button class="row" onclick={() => (S.modal = { kind: 'add', chat: c.id })}><span class="pl"><UserPlus size={20} /></span><b>{t('add_members')}</b></button>{/if}
      {#each mem as [u, r] (u)}{@const m = people.get(u)}<button class="row" onclick={(e) => member(e, u, r)} oncontextmenu={(e) => member(e, u, r)}><Avatar id={u} name={m?.name} src={m?.avatar} size={40} on={u === S.me ? null : m?.on} /><span class="grow"><b class="cut" style="display:block" dir="auto">{m?.name ?? '…'}{u === S.me ? ` (${t('you')})` : ''}</b></span>{#if r !== 'member'}<span class="dim small">{t(r as any)}</span>{/if}</button>{/each}
    {/if}
    <div class="seg tb">{#each [['media', 'media'], ['file', 'files'], ['voice', 'voices'], ['link', 'link']] as const as [k, l]}<button class:on={tab === k} onclick={() => (tab = k)}>{t(l)}</button>{/each}</div>
    {#key tab}<div in:fade={{ duration: 140 }}>
      {#if !list.length}<div class="empty sm">{t('nothing_found')}</div>
      {:else if tab === 'media'}<div class="gal">{#each pics as f, i (f.root + i)}<button onclick={() => { const l = pics.filter((x) => fileSt(x).s === 'have'); if (fileSt(f).s === 'have') S.viewer = { list: l, i: l.indexOf(f) }; else act('file.get', { root: f.root }) }} aria-label={f.name}>{#if fileSt(f).s === 'have' && f.mime.startsWith('image/')}<img src={fileUrl(f.root)} alt={f.name} loading="lazy" />{:else if f.thumb}<img src={f.thumb} alt="" />{/if}</button>{/each}</div>
      {:else if tab === 'link'}{#each links as l}<div class="lk"><a href={l.u} target="_blank" rel="noopener noreferrer" dir="ltr">{l.u}</a><button class="dim small" onclick={() => openChat(c.id, l.m.id)}>{brief(l.m.ts)}</button></div>{/each}
      {:else}{#each list as m (m.id)}<div class="fl"><Media files={m.files ?? []} /></div>{/each}{/if}
    </div>{/key}
  </div>
</aside>

<style>
  aside { height: 100%; display: flex; flex-direction: column; background: var(--side); border-inline-start: 1px solid var(--line); padding-top: env(safe-area-inset-top); } header { display: flex; justify-content: space-between; align-items: center; height: 64px; padding-inline: 20px 12px; } .bd { flex: 1; padding: 0 12px 24px; }
  .top { display: grid; justify-items: center; gap: 4px; text-align: center; padding: 8px 8px 16px; } .top .field { margin-top: 8px; } .two { display: flex; gap: 8px; margin-top: 8px; } h2 { font-size: 1.35em; display: flex; align-items: center; gap: 6px; margin-top: 8px; } h2 :global(svg) { color: var(--acc); } .ab { white-space: pre-wrap; margin-top: 6px; user-select: text; } .av { position: relative; opacity: 1 !important; } .cam { position: absolute; inset-block-end: 0; inset-inline-end: 0; width: 34px; height: 34px; border-radius: 50%; background: var(--acc); color: var(--acc-ink); display: grid; place-items: center; border: 3px solid var(--side); }
  .acts { border-block: 1px solid var(--line); padding: 6px 0; } .row > :global(svg) { color: var(--dim); flex: none; } .bad, .bad > :global(svg) { color: var(--bad) !important; } h3 { font-size: 0.86em; color: var(--dim); padding: 14px 12px 4px; } .pl { width: 40px; height: 40px; border-radius: 50%; background: var(--acc-soft); color: var(--acc); display: grid; place-items: center; }
  .tb { margin: 18px 0 10px; font-size: 0.9em; } .gal { display: grid; grid-template-columns: repeat(3, 1fr); gap: 3px; border-radius: 12px; overflow: hidden; } .gal button { aspect-ratio: 1; background: var(--hover); overflow: hidden; } .gal img { width: 100%; height: 100%; object-fit: cover; transition: transform 0.3s; } .gal button:hover img { transform: scale(1.06); } .fl { padding: 5px 8px; } .lk { display: flex; gap: 10px; padding: 8px; align-items: baseline; } .lk a { flex: 1; overflow-wrap: anywhere; color: var(--acc); } .empty.sm { height: auto; padding: 24px; }
</style>
