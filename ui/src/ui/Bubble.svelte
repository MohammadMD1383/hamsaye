<script lang="ts">
  import { fly, scale } from 'svelte/transition'
  import { backOut, cubicOut } from 'svelte/easing'
  import { Check, Copy, CornerUpLeft, Forward, Info, Pencil, Phone, PhoneMissed, Pin, PinOff, SquareCheckBig, Trash2, Video, Lock, Timer } from '@lucide/svelte'
  import { callText, clock, full, gist, hue, onlyEmoji, plain, rich } from '../lib/format'
  import { act, isRtl, nameOf, num, openChat, people, S, t, toast, dm, type Chat, type Message } from '../lib/store.svelte'
  import { quick as fast } from '../lib/emoji'
  import { startCall } from '../lib/call.svelte'
  import Avatar from './Avatar.svelte'
  import Media from './Media.svelte'
  import Ticks from './Ticks.svelte'
  let { m, c, first, last, picking, picked, reply, edit, pick, jump, flash }: { m: Message; c: Chat; first: boolean; last: boolean; picking: boolean; picked: boolean; reply: (m: Message) => void; edit: (m: Message) => void; pick: (m: Message) => void; jump: (id: string) => void; flash: boolean } = $props()
  const mine = $derived(m.user === S.me)
  const group = $derived(c.kind !== 'dm' && c.kind !== 'self')
  const admin = $derived(c.role === 'owner' || c.role === 'admin')
  const big = $derived(!m.files?.length && !m.reply && !!m.text && onlyEmoji(m.text))
  const media = $derived(!!m.files?.length && m.files.every((f) => !f.voice && f.w && /^(image|video)\//.test(f.mime)))
  const p = $derived(people.get(m.user))
  const votes = $derived(m.votes ?? {})
  const total = $derived(Object.keys(votes).length)
  const mineV = $derived(votes[S.me] ?? [])

  function del() {
    S.modal = { kind: 'delete', ids: [m.id], chat: c.id, all: mine || (group && admin) }
  }
  function menu(x: number, y: number) {
    if (picking) return pick(m)
    const canWrite = !c.left && (c.kind !== 'channel' || admin)
    S.menu = {
      x, y, quick: c.left ? undefined : react,
      items: [
        canWrite && { icon: CornerUpLeft, label: t('reply'), do: () => reply(m) },
        m.text && { icon: Copy, label: t('copy'), do: async () => { await navigator.clipboard.writeText(m.text!); toast(t('copied')) } },
        mine && !m.call && !m.poll && !c.left && { icon: Pencil, label: t('edit'), do: () => edit(m) },
        (!group || admin) && { icon: m.pinned ? PinOff : Pin, label: t(m.pinned ? 'unpin' : 'pin'), do: () => act('pin', { chat: c.id, id: m.id, on: !m.pinned }) },
        !m.call && { icon: Forward, label: t('forward'), do: () => (S.modal = { kind: 'forward', msgs: [m] }) },
        m.poll && !m.closed && (mine || admin) && { icon: Lock, label: t('close_poll'), do: () => act('poll.close', { chat: c.id, id: m.id }) },
        { icon: SquareCheckBig, label: t('select'), do: () => pick(m) },
        mine && c.kind !== 'self' && { icon: Info, label: t('info'), do: () => (S.modal = { kind: 'msginfo', m, chat: c.id }) },
        { icon: Trash2, label: t('del'), bad: true, do: del },
      ],
    }
  }
  const react = (e: string) => act('react', { chat: c.id, id: m.id, emoji: e, on: !m.reactions?.[e]?.includes(S.me) })
  function vote(i: number) {
    if (m.closed || c.left) return
    const v = m.poll.multi ? (mineV.includes(i) ? mineV.filter((x) => x !== i) : [...mineV, i]) : mineV.includes(i) ? [] : [i]
    act('vote', { chat: c.id, id: m.id, opts: v })
  }
  function click(e: MouseEvent) {
    if (picking) { e.preventDefault(); e.stopPropagation(); return pick(m) }
    const el = e.target as HTMLElement
    if (el.classList.contains('spoiler')) el.classList.add('shown')
    const u = el.dataset.user
    if (u && u !== 'all' && u !== S.me) dm(u)
  }
  // touch: swipe towards the start to reply, hold for the menu
  let dx = $state(0)
  let sx = 0, sy = 0, hold: any, drag = false
  function down(e: PointerEvent) {
    if (e.pointerType === 'mouse') return
    sx = e.clientX; sy = e.clientY; drag = false
    hold = setTimeout(() => { navigator.vibrate?.(12); menu(sx, sy) }, 430)
  }
  function move(e: PointerEvent) {
    if (!sx) return
    const d = (e.clientX - sx) * (isRtl() ? -1 : 1)
    if (Math.abs(e.clientY - sy) > 12 && !drag) { clearTimeout(hold); sx = 0; return }
    if (d < -8) { clearTimeout(hold); drag = true; dx = Math.max(-70, d) }
  }
  function up() {
    clearTimeout(hold)
    if (drag && dx < -48 && !picking) reply(m)
    sx = 0; dx = 0
  }
  const enter = (n: Element) => (m.fresh ? fly(n, { y: 22, x: (mine ? 24 : -24) * (isRtl() ? -1 : 1), duration: 340, easing: cubicOut }) : { duration: 0 })
</script>

<div class="line" class:mine class:picking class:picked class:flash class:last id="m-{m.id}" in:enter out:scale|local={{ start: 0.8, duration: 170 }}>
  {#if picking}<span class="chk" class:on={picked} in:scale={{ duration: 160 }}>{#if picked}<Check size={15} strokeWidth={3} />{/if}</span>{/if}
  {#if group && !mine}<span class="who">{#if last}<button onclick={() => dm(m.user)} aria-label={p?.name}><Avatar id={m.user} name={p?.name} src={p?.avatar} size={34} /></button>{/if}</span>{/if}
  <!-- svelte-ignore a11y_no_static_element_interactions, a11y_click_events_have_key_events -->
  <div class="bub" class:big class:media class:tail={last && !big} style="transform:translateX({dx * (isRtl() ? -1 : 1)}px)" onclickcapture={picking ? click : undefined} onclick={click} oncontextmenu={(e) => { if (e.target instanceof HTMLAnchorElement) return; e.preventDefault(); menu(e.clientX, e.clientY) }} ondblclick={(e) => { if (!(e.target as HTMLElement).closest('button,a')) { getSelection()?.empty(); react(fast[1]) } }} onpointerdown={down} onpointermove={move} onpointerup={up} onpointercancel={up}>
    {#if group && !mine && first}<div class="name" style="--h:{hue(m.user)}"><bdi class="cut">{p?.name ?? '…'}</bdi>{#if c.members[m.user] === 'owner' || c.members[m.user] === 'admin'}<small>{t(c.members[m.user] as any)}</small>{/if}</div>{/if}
    {#if m.fwd}<div class="fwd">{t('fwd_from', { n: nameOf(m.fwd) })}</div>{/if}
    {#if m.reply}<button class="quote" onclick={() => jump(m.reply!)}><b class="cut">{m.quoted ? nameOf(m.quoted.user) : ''}</b><span class="cut" dir="auto">{m.quoted ? gist(m.quoted) : t('deleted_msg')}</span></button>{/if}
    {#if m.files?.length}<Media files={m.files} {mine} />{/if}
    {#if m.call}
      <button class="call" onclick={() => startCall(c.peer, m.call.video)}><span class="ci" class:miss={!m.call.dur}>{#if m.call.video}<Video size={20} />{:else if m.call.dur}<Phone size={20} />{:else}<PhoneMissed size={20} />{/if}</span><span>{callText(m)}</span></button>
    {/if}
    {#if m.poll}
      <div class="poll"><b dir="auto">{m.poll.q}</b><small>{m.closed ? t('final') : m.poll.multi ? t('multi') : t('poll')}</small>
        {#each m.poll.opts as o, i}
          {@const n = Object.values(votes).filter((v) => v.includes(i)).length}
          {@const pc = total ? Math.round((n / total) * 100) : 0}
          <button class="opt" onclick={() => vote(i)} disabled={m.closed} aria-pressed={mineV.includes(i)} title={m.poll.anon ? '' : Object.entries(votes).filter(([, v]) => v.includes(i)).map(([u]) => nameOf(u)).join(', ')}><span class="o"><span class="rd" class:sq={m.poll.multi} class:on={mineV.includes(i)}>{#if mineV.includes(i)}<Check size={13} strokeWidth={3.4} />{/if}</span><span class="grow" dir="auto">{o}</span>{#if mineV.length || m.closed}<em>{num(pc)}{isRtl() ? '٪' : '%'}</em>{/if}</span>{#if mineV.length || m.closed}<span class="bar"><i style="width:{pc}%"></i></span>{/if}</button>
        {/each}<small>{total ? t('votes_n', { n: total }) : t('no_votes')}</small></div>
    {/if}
    {#if m.text}<div class="rich" class:cap={media}>{@html rich(m.text, m.mentions)}</div>{/if}
    <div class="foot" class:over={media && !m.text}>
      {#if m.reactions}<span class="rs">{#each Object.entries(m.reactions) as [e, us] (e)}<button class="r" class:on={us.includes(S.me)} onclick={(x) => (x.stopPropagation(), react(e))} title={us.map(nameOf).join(', ')} in:scale={{ start: 0.2, duration: 330, easing: backOut }} out:scale={{ duration: 120 }}><span>{e}</span>{#if us.length > 1 || group}{num(us.length)}{/if}</button>{/each}</span>{/if}
      <span class="meta" title={full(m.ts)}>{#if m.exp}<Timer size={12} />{/if}{#if m.pinned}<Pin size={12} />{/if}{#if m.edited}<span>{t('edited')}</span>{/if}<span>{clock(m.ts)}</span>{#if mine}<Ticks r={m.rcpt} />{/if}</span>
    </div>
  </div>
</div>

<style>
  .line { display: flex; align-items: flex-end; gap: 7px; padding: 1.5px 0; transition: background 0.4s; } .line.last { padding-bottom: 8px; } .mine { justify-content: flex-end; }
  .picking { cursor: pointer; } .picked { background: color-mix(in srgb, var(--acc) 14%, transparent); box-shadow: 0 0 0 100vw color-mix(in srgb, var(--acc) 14%, transparent); clip-path: inset(0 -100vw); }
  .flash .bub { animation: flash 1.5s ease-out; } @keyframes flash { 0%, 45% { box-shadow: 0 0 0 4px var(--sun); } }
  .who { width: 34px; flex: none; }
  .chk { width: 23px; height: 23px; border-radius: 50%; border: 2px solid var(--faint); margin-inline-end: auto; align-self: center; display: grid; place-items: center; flex: none; } .chk.on { background: var(--acc); border-color: var(--acc); color: var(--acc-ink); }
  .bub { position: relative; min-width: 72px; max-width: min(560px, 82%); padding: 6px 11px 5px; background: var(--in); color: var(--in-ink); border-radius: 17px; box-shadow: 0 1px 1.5px #0a2a301f; touch-action: pan-y; }
  .bub.tail { border-end-start-radius: 5px; } .mine .bub { background: var(--out); color: var(--out-ink); --link: #fff; --knob: #ffffff; --knob-ink: var(--out); --tick: #ffd27d; } .mine .bub.tail { border-end-start-radius: 17px; border-end-end-radius: 5px; }
  .bub.big { background: none !important; box-shadow: none; color: var(--ink) !important; } .big .rich { font-size: 50px; line-height: 1.2; } .mine .big { --tick: var(--sun); }
  .bub.media { padding: 4px; } .media .rich, .media .name, .media .fwd { padding: 3px 8px 0; } .media .foot:not(.over) { padding: 0 8px 2px; } .media .quote { margin: 2px 2px 5px; }
  .name { font-weight: 670; font-size: 0.92em; color: oklch(0.52 0.13 var(--h)); display: flex; gap: 8px; justify-content: space-between; } :global([data-theme='dark']) .name { color: oklch(0.78 0.1 var(--h)); } .name small { color: var(--dim); font-weight: 450; }
  .fwd { font-size: 0.88em; opacity: 0.8; font-style: italic; }
  .quote { display: block; width: 100%; max-width: 100%; text-align: start; border-inline-start: 3px solid currentColor; border-radius: 6px 10px 10px 6px; background: color-mix(in srgb, currentColor 9%, transparent); padding: 3px 10px; margin: 2px 0 5px; font-size: 0.92em; overflow: hidden; } .quote b, .quote span { display: block; } .quote span { opacity: 0.8; }
  .foot { display: flex; align-items: flex-end; justify-content: flex-end; gap: 8px; flex-wrap: wrap; margin-top: 1px; } .meta { display: inline-flex; align-items: center; gap: 4px; font-size: 11.5px; line-height: 17px; opacity: 0.68; white-space: nowrap; margin-inline-start: auto; } .mine .meta { opacity: 0.95; color: var(--out-dim); } .mine .big .meta { color: var(--dim); }
  .over { position: absolute; inset-block-end: 9px; inset-inline: 9px; margin: 0; pointer-events: none; } .over .r { pointer-events: auto; } .over .meta { background: #0008; color: #fff !important; opacity: 1; padding: 1px 8px; border-radius: 10px; }
  .rs { display: flex; flex-wrap: wrap; gap: 4px; padding: 3px 0 2px; flex: 1; } .r { display: inline-flex; align-items: center; gap: 4px; height: 27px; padding: 0 8px; border-radius: 14px; background: color-mix(in srgb, currentColor 11%, transparent); font-size: 13px; font-weight: 600; transition: transform 0.15s var(--ease), background 0.15s; } .r span { font-size: 16px; line-height: 1; } .r:hover { transform: scale(1.07); } .r.on { background: var(--sun); color: var(--sun-ink); } .over .r:not(.on) { background: #0009; color: #fff; } .big .r { background: var(--side); }
  .call { display: flex; align-items: center; gap: 11px; font-weight: 600; padding: 4px 0; } .ci { width: 42px; height: 42px; border-radius: 50%; display: grid; place-items: center; background: color-mix(in srgb, currentColor 14%, transparent); } .ci.miss { color: var(--sun); }
  .poll { display: grid; gap: 7px; min-width: min(290px, 62vw); padding: 3px 0; } .poll small { opacity: 0.75; } .poll b { line-height: 1.35; } .opt { opacity: 1 !important; } .o { display: flex; gap: 10px; align-items: center; } .o em { font-style: normal; font-weight: 650; font-size: 0.9em; } .rd { width: 21px; height: 21px; border-radius: 50%; border: 2px solid currentColor; opacity: 0.6; display: grid; place-items: center; flex: none; } .rd.sq { border-radius: 6px; } .rd.on { opacity: 1; background: var(--sun); border-color: var(--sun); color: var(--sun-ink); } .bar { display: block; height: 5px; border-radius: 3px; background: color-mix(in srgb, currentColor 15%, transparent); margin: 5px 0 0; margin-inline-start: 31px; overflow: hidden; } .bar i { display: block; height: 100%; background: var(--sun); border-radius: 3px; transition: width 0.55s var(--ease); }
</style>
