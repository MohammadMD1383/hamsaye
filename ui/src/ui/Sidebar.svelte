<script lang="ts">
  import { flip } from 'svelte/animate'
  import { fade, fly, slide } from 'svelte/transition'
  import { cubicOut } from 'svelte/easing'
  import { Archive, BellOff, ChevronDown, DoorOpen, Hash, KeyRound, MessageCircle, Pin, Plus, Search, Settings, Users, X, ArchiveRestore, Eraser, LogOut, Bell, PinOff, Megaphone } from '@lucide/svelte'
  import { call } from '../lib/api'
  import { brief, gist, ago, plain } from '../lib/format'
  import { act, chatAvatar, chatName, chats, dm, muted, nameOf, num, openChat, people, S, setting, stateSet, t, typing, type Chat, type Message } from '../lib/store.svelte'
  import Avatar from './Avatar.svelte'
  import Ticks from './Ticks.svelte'

  let q = $state('')
  let found = $state<Message[]>([])
  let arch = $state(false)
  let timer: any
  $effect(() => {
    const s = q.trim()
    clearTimeout(timer)
    if (!s) return void (found = [])
    timer = setTimeout(async () => { const r = await call('search', { q: s }).catch(() => []); if (q.trim() === s) found = r }, 160)
  })
  const low = (s: string) => s.toLocaleLowerCase().replace(/ي/g, 'ی').replace(/ك/g, 'ک').replace(/\u200c/g, '')
  const all = $derived([...chats.values()].filter((c) => (c.kind === 'self' || !c.empty || c.draft || c.kind === 'dm' && S.open === c.id) && !(c.gone && c.ts <= c.gone)).sort((a, b) => +!!b.pin - +!!a.pin || b.ts - a.ts))
  const shown = $derived(q.trim() ? all.filter((c) => low(chatName(c)).includes(low(q.trim()))) : all.filter((c) => !!c.arch === arch))
  const archived = $derived(all.filter((c) => c.arch))
  const folks = $derived([...people.values()].filter((p) => !p.me && low(p.name).includes(low(q.trim()))).sort((a, b) => +!!b.on - +!!a.on || a.name.localeCompare(b.name)))
  const rooms = $derived(S.rooms.filter((r) => low(r.name).includes(low(q.trim()))))
  const unread = $derived(all.reduce((n, c) => n + (muted(c) ? 0 : c.unread), 0))
  $effect(() => { document.title = unread ? `(${unread}) ${t('app')}` : t('app') })

  function menu(e: MouseEvent, c: Chat) {
    e.preventDefault()
    S.menu = { x: e.clientX, y: e.clientY, items: [
      { icon: c.pin ? PinOff : Pin, label: t(c.pin ? 'unpin_chat' : 'pin_chat'), do: () => stateSet(`pin:${c.id}`, !c.pin) },
      c.kind !== 'self' && { icon: muted(c) ? Bell : BellOff, label: t(muted(c) ? 'unmute' : 'mute'), do: () => stateSet(`mute:${c.id}`, !muted(c)) },
      { icon: c.arch ? ArchiveRestore : Archive, label: t(c.arch ? 'unarchive' : 'archive'), do: () => stateSet(`arch:${c.id}`, !c.arch) },
      { icon: Eraser, label: t('clear'), do: () => (S.modal = { kind: 'confirm', text: t('clear_q'), yes: t('clear'), bad: true, do: () => stateSet(`clear:${c.id}`, Date.now()) }) },
      !['self', 'dm'].includes(c.kind) && !c.left && { icon: LogOut, bad: true, label: t('leave'), do: () => (S.modal = { kind: 'confirm', text: t('leave_q', { n: c.name }), yes: t('leave'), bad: true, do: () => act('group.leave', { chat: c.id }) }) },
      c.left && { icon: X, bad: true, label: t('del'), do: () => stateSet(`gone:${c.id}`, Date.now()) },
    ] }
  }
  function add(e: MouseEvent) {
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect()
    S.menu = { x: document.dir === 'rtl' ? r.right : r.left, y: r.top, items: [
      { icon: Users, label: t('new_group'), do: () => (S.modal = { kind: 'new', type: 'group' }) },
      { icon: Megaphone, label: t('new_channel'), do: () => (S.modal = { kind: 'new', type: 'channel' }) },
      { icon: DoorOpen, label: t('new_room'), do: () => (S.modal = { kind: 'new', type: 'public' }) },
    ] }
  }
  async function room(r: any) {
    const c = chats.get(r.chat)
    if (!c || c.left) { if (!(await act('room.join', { chat: r.chat }))) return; chats.set(r.chat, await call('chat', { chat: r.chat })) }
    S.tab = 'chats'
    openChat(r.chat)
  }
  const typers = (id: string) => Object.keys(typing.get(id) ?? {})
  function press(n: HTMLElement, c: Chat) {
    let h: any
    const off = () => clearTimeout(h)
    const on = (e: PointerEvent) => { if (e.pointerType !== 'mouse') h = setTimeout(() => menu(e as any, c), 480) }
    n.addEventListener('pointerdown', on); for (const x of ['pointerup', 'pointermove', 'pointercancel']) n.addEventListener(x, off)
  }
</script>

<aside>
  <header>
    <label class="find"><Search size={18} /><input bind:value={q} placeholder={t('search')} aria-label={t('search')} dir="auto" id="find" onkeydown={(e) => { if (e.key === 'Escape') { e.stopPropagation(); q = ''; e.currentTarget.blur() } if (e.key === 'Enter' && shown[0]) { openChat(shown[0].id); q = '' } }} />{#if q}<button onclick={() => (q = '')} aria-label={t('close')}><X size={17} /></button>{/if}</label>
    <button class="ico" class:on={S.panel === 'settings'} onclick={() => (S.panel = S.panel === 'settings' ? null : 'settings')} aria-label={t('settings')}><Settings size={21} /></button>
  </header>
  {#if !S.up}<div class="re" transition:slide={{ duration: 180 }}>{t('reconnecting')}</div>{/if}
  {#if S.main && !S.settings.phraseSeen && S.tab === 'chats' && !q}
    <div class="nudge" transition:slide={{ duration: 200 }}><button class="grow" onclick={() => { S.panel = 'settings'; S.modal = { kind: 'phrase' } }}><KeyRound size={18} />{t('phrase_nudge')}</button><button class="x" aria-label={t('close')} onclick={() => setting({ phraseSeen: true })}><X size={16} /></button></div>
  {/if}

  <div class="scroll list">
    {#if q.trim()}
      {#each shown as c (c.id)}{@render chat(c)}{/each}
      {#if folks.length}<h3>{t('people')}</h3>{#each folks as p (p.id)}{@render person(p)}{/each}{/if}
      {#if found.length}<h3>{t('messages')}</h3>
        {#each found as m (m.id)}
          {@const c = chats.get(m.chat)}
          {#if c}<button class="row" onclick={() => openChat(m.chat, m.id)}><Avatar id={c.kind === 'dm' ? c.peer : c.id} name={chatName(c)} src={chatAvatar(c)} kind={c.kind} size={42} /><span class="grow"><span class="top"><b class="cut">{chatName(c)}</b><time>{brief(m.ts)}</time></span><span class="cut dim small sub" dir="auto">{nameOf(m.user)}: {gist(m)}</span></span></button>{/if}
        {/each}{/if}
      {#if !shown.length && !folks.length && !found.length}<div class="empty">{t('nothing_found')}</div>{/if}
    {:else if S.tab === 'chats'}
      {#if archived.length}
        <button class="row fold" onclick={() => (arch = !arch)}><span class="box"><Archive size={20} /></span><b class="grow">{t(arch ? 'chats' : 'archived')}</b><span class="dim small">{num(arch ? all.length - archived.length : archived.length)}</span><span class="chev" class:up={arch}><ChevronDown size={18} /></span></button>
      {/if}
      {#each shown as c (c.id)}<div animate:flip={{ duration: 280, easing: cubicOut }} in:fade={{ duration: 160 }}>{@render chat(c)}</div>{/each}
      {#if all.length <= 1}<div class="empty hint"><MessageCircle size={34} strokeWidth={1.4} /><b>{t('no_chats')}</b><span>{t('no_chats_d')}</span><button class="btn soft" onclick={() => (S.tab = 'people')}>{t('people')}</button></div>{/if}
    {:else if S.tab === 'people'}
      {#each folks as p (p.id)}<div animate:flip={{ duration: 280 }}>{@render person(p)}</div>{:else}
        <div class="empty"><span class="radar"><i></i><i></i><Users size={28} /></span><b>{t('no_people')}</b><span>{t('no_people_d')}</span><button class="btn soft" onclick={() => { S.panel = 'settings'; S.modal = null; setting({ page: 'network' }) }}>{t('network')}</button></div>{/each}
    {:else}
      {#each rooms as r (r.chat)}
        {@const c = chats.get(r.chat)}
        <button class="row" onclick={() => room(r)}><Avatar id={r.chat} name={r.name} src={r.avatar} kind="public" /><span class="grow"><b class="cut" style="display:block">{r.name}</b><span class="cut dim small" style="display:block" dir="auto">{r.about || nameOf(r.user)}</span></span><span class="pill" class:in={c && !c.left}>{t(c && !c.left ? 'joined' : 'join')}</span></button>
      {:else}<div class="empty"><Hash size={34} strokeWidth={1.4} /><b>{t('no_rooms')}</b><span>{t('no_rooms_d')}</span><button class="btn soft" onclick={() => (S.modal = { kind: 'new', type: 'public' })}>{t('new_room')}</button></div>{/each}
    {/if}
  </div>

  <nav>
    {#each [['chats', MessageCircle], ['people', Users], ['rooms', DoorOpen]] as const as [k, I]}
      <button class:on={S.tab === k && !q} onclick={() => { S.tab = k; q = '' }} aria-current={S.tab === k ? 'page' : undefined}><span class="i"><I size={21} />{#if k === 'chats' && unread}<em class="badge" in:fly={{ y: 6, duration: 160 }}>{num(unread)}</em>{/if}</span><span>{t(k)}</span></button>
    {/each}
    <button class="new" onclick={add} aria-label={t('new_group')}><Plus size={22} /></button>
  </nav>
</aside>

{#snippet chat(c: Chat)}
  {@const ty = typers(c.id)}
  {@const p = c.kind === 'dm' ? people.get(c.peer) : null}
  <button class="row chat" class:sel={S.open === c.id} onclick={() => (openChat(c.id), (q = ''))} oncontextmenu={(e) => menu(e, c)} use:press={c}>
    <Avatar id={c.kind === 'dm' ? c.peer : c.id} name={chatName(c)} src={chatAvatar(c)} kind={c.kind} on={p?.on} />
    <span class="grow">
      <span class="top"><b class="cut" dir="auto">{chatName(c)}</b>{#if muted(c)}<BellOff size={14} class="mu" />{/if}{#if c.last?.user === S.me && c.last.kind === 'msg'}<Ticks r={c.last.rcpt} />{/if}<time>{brief(c.last?.ts ?? 0)}</time></span>
      <span class="top low">
        <span class="cut sub" dir="auto">
          {#if ty.length}<span class="ty">{ty.length === 1 ? (c.kind === 'dm' ? t('typing') : `${nameOf(ty[0])} ${t('typing')}`) : t('typing_n', { n: ty.length })}…</span>
          {:else if c.draft && S.open !== c.id}<span class="dr">✎</span> {plain(c.draft)}
          {:else if c.last}{#if c.last.kind === 'msg' && c.kind !== 'dm' && c.kind !== 'self'}<bdi class="who">{nameOf(c.last.user)}:</bdi>&nbsp;{/if}{gist(c.last)}
          {:else if c.kind === 'self'}{t('saved_d')}{/if}
        </span>
        {#if c.mentions}<em class="badge">@</em>{/if}{#if c.unread}<em class="badge" class:quiet={muted(c)}>{num(c.unread)}</em>{:else if c.pin}<Pin size={14} class="mu" />{/if}
      </span>
    </span>
  </button>
{/snippet}
{#snippet person(p: any)}
  <button class="row" onclick={() => (dm(p.id), (q = ''))}><Avatar id={p.id} name={p.name} src={p.avatar} on={p.on} /><span class="grow"><b class="cut" style="display:block" dir="auto">{p.name}</b><span class="cut dim small" style="display:block" dir="auto">{p.status || (p.on ? t(p.on === 'on' ? 'online' : p.on) : p.seen ? t('last_seen', { t: ago(p.seen) }) : t('never_seen'))}</span></span></button>
{/snippet}

<style>
  aside { display: flex; flex-direction: column; height: 100%; background: var(--side); min-width: 0; padding-top: env(safe-area-inset-top); }
  header { display: flex; gap: 6px; padding: 12px 10px 8px 12px; padding-inline: 12px 10px; }
  .find { flex: 1; display: flex; align-items: center; gap: 9px; padding: 0 13px; height: 42px; border-radius: 14px; background: var(--hover); color: var(--dim); border: 1.5px solid transparent; transition: 0.18s; min-width: 0; }
  .find:focus-within { background: var(--surface); border-color: var(--acc); color: var(--acc); }
  .find input { flex: 1; min-width: 0; border: 0; background: none; color: var(--ink); outline: none; }
  .find input::placeholder { color: var(--dim); }
  .list { flex: 1; padding: 2px 8px 10px; }
  h3 { font-size: 0.85em; font-weight: 650; color: var(--dim); padding: 14px 12px 4px; }
  .chat.sel { background: var(--acc-soft); }
  .top { display: flex; align-items: center; gap: 6px; }
  .top b { flex: 1; font-weight: 620; }
  .top time { font-size: 12.5px; color: var(--faint); flex: none; }
  .top :global(.mu) { color: var(--faint); flex: none; }
  .low { min-height: 23px; } .sub { flex: 1; color: var(--dim); font-size: 0.93em; display: block; }
  .ty { color: var(--acc); font-weight: 550; } .dr { color: var(--bad); } .who { color: var(--ink); opacity: 0.8; }
  nav { display: flex; align-items: center; gap: 2px; padding: 6px 10px calc(8px + env(safe-area-inset-bottom)); border-top: 1px solid var(--line); }
  nav button:not(.new) { flex: 1; display: grid; justify-items: center; font-size: 12px; font-weight: 550; color: var(--dim); padding: 5px 0 3px; border-radius: 12px; transition: color 0.15s; }
  nav .i { position: relative; padding: 3px 16px; border-radius: 12px; display: grid; transition: background 0.22s, transform 0.25s var(--ease); }
  nav button.on { color: var(--acc); } nav .on .i { background: var(--acc-soft); } nav button:active .i { transform: scale(0.9); }
  nav .badge { position: absolute; inset-block-start: -5px; inset-inline-start: 58%; height: 18px; min-width: 18px; padding: 0 5px; font-size: 11px; font-style: normal; }
  em { font-style: normal; }
  .new { width: 46px; height: 46px; margin-inline-start: 6px; border-radius: 15px; background: var(--acc); color: var(--acc-ink); display: grid; place-items: center; transition: transform 0.3s var(--ease); } .new:hover { transform: rotate(90deg); }
  .pill { padding: 5px 13px; border-radius: 11px; background: var(--acc); color: var(--acc-ink); font-weight: 600; font-size: 0.86em; } .pill.in { background: var(--hover); color: var(--dim); }
  .fold .box { width: 48px; display: grid; place-items: center; color: var(--dim); } .chev { color: var(--faint); transition: transform 0.25s; display: grid; } .chev.up { transform: rotate(180deg); }
  .hint { height: auto; padding-top: 60px; } .empty .btn { margin-top: 10px; }
  .re { text-align: center; font-size: 0.85em; padding: 4px; background: var(--sun); color: var(--sun-ink); }
  .nudge { display: flex; align-items: center; margin: 2px 12px 6px; border-radius: 13px; background: color-mix(in srgb, var(--sun) 20%, transparent); font-weight: 550; font-size: 0.92em; } .nudge .grow { display: flex; align-items: center; gap: 10px; padding: 10px 13px; } .nudge .x { padding: 10px 12px; color: var(--dim); }
  .radar { position: relative; display: grid; place-items: center; width: 92px; height: 92px; color: var(--acc); } .radar i { position: absolute; inset: 0; border-radius: 50%; border: 2px solid var(--acc); opacity: 0; animation: ping 2.6s ease-out infinite; } .radar i + i { animation-delay: 1.3s; }
  @keyframes ping { 0% { transform: scale(0.35); opacity: 0.7; } 100% { transform: scale(1); opacity: 0; } }
</style>
