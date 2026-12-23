<script lang="ts">
  import { ArrowLeft, ArrowRight, Bell, Camera, ChevronLeft, ChevronRight, HardDrive, Laptop, Monitor, MonitorSmartphone, Network, Palette, Plus, Radar, Shield, Smartphone, X } from '@lucide/svelte'
  import { fly } from 'svelte/transition'
  import { ago, bytes, rate } from '../lib/format'
  import { avatarFrom } from '../lib/media'
  import { act, fail, isRtl, lang, nameOf, num, people, S, setPresence, setting, t, toast } from '../lib/store.svelte'
  import Avatar from './Avatar.svelte'
  type Page = '' | 'profile' | 'devices' | 'security' | 'network' | 'storage' | 'look' | 'notifications'
  // svelte-ignore state_referenced_locally
  let page = $state<Page>(S.settings.page ?? '')
  $effect(() => { if (S.settings.page) { page = S.settings.page; S.settings.page = ''; setting({ page: '' }) } })
  const me = $derived(people.get(S.me)!)
  // svelte-ignore state_referenced_locally
  let f = $state({ name: me?.name ?? '', about: me?.about ?? '', status: me?.status ?? '', avatar: me?.avatar ?? '' })
  let pick: HTMLInputElement | undefined = $state()
  let net = $state<any>(null), sto = $state<any>(null), addr = $state(''), team = $state(''), scanning = $state(false)
  async function loadNet() { net = await act('net'); }
  $effect(() => { if (page === 'network' || page === 'security') { loadNet().then(() => (team = net?.team ?? '')); const i = setInterval(loadNet, 2500); return () => clearInterval(i) } if (page === 'storage') act('storage').then((s) => (sto = s)) })
  const items = [['profile', null, 'profile'], ['devices', MonitorSmartphone, 'devices'], ['security', Shield, 'security'], ['network', Network, 'network'], ['notifications', Bell, 'notifications'], ['look', Palette, 'look'], ['storage', HardDrive, 'storage']] as const
  const Next = $derived(isRtl() ? ChevronLeft : ChevronRight), Back = $derived(isRtl() ? ArrowRight : ArrowLeft)
  const dirty = $derived(!!me && (f.name !== me.name || f.about !== me.about || f.status !== me.status || f.avatar !== me.avatar))
  async function save() { if (await act('profile.set', f)) toast(t('done')) }
  async function scan() { scanning = true; const n = await act('net.scan'); scanning = false; if (n !== undefined) toast(t('scan_found', { n })) }
  const plat = (p: string) => (/android|ios/.test(p) ? Smartphone : /mac/.test(p) ? Laptop : Monitor)
  async function notif(on: boolean) { if (on && 'Notification' in window && Notification.permission === 'default') await Notification.requestPermission(); setting({ notify: on }) }
  const dots: Record<string, string> = { teal: '#0a7880', indigo: '#4353b4', rose: '#a83a5b', olive: '#587025', graphite: '#3e4f58' }
</script>

{#snippet sw(k: string, l: string, d = '', def = true)}
  <button class="row it" role="switch" aria-checked={(S.settings[k] ?? def) === true} onclick={() => (k === 'notify' ? notif(!S.settings.notify) : setting({ [k]: !(S.settings[k] ?? def) }))}><span class="grow"><b>{l}</b>{#if d}<small>{d}</small>{/if}</span><span class="sw" class:on={(S.settings[k] ?? def) === true}></span></button>
{/snippet}

<aside>
  <header>{#if page}<button class="ico" onclick={() => (page = '')} aria-label={t('back')}><Back size={21} /></button>{/if}<b class="grow">{page ? t(page) : t('settings')}</b><button class="ico" onclick={() => (S.panel = null)} aria-label={t('close')}><X size={20} /></button></header>
  <div class="scroll bd">
    {#key page}<div class="pg" in:fly={{ x: (page ? 26 : -26) * (isRtl() ? -1 : 1), duration: 230 }}>
      {#if !page}
        {#each items as [k, I, l]}
          {#if k === 'profile'}<button class="row me" onclick={() => (page = 'profile')}><Avatar id={S.me} name={me?.name} src={me?.avatar} size={60} /><span class="grow"><b class="cut" style="display:block;font-size:1.15em" dir="auto">{me?.name}</b><span class="dim cut" style="display:block" dir="auto">{me?.status || t('profile')}</span></span><Next size={19} /></button>
            <div class="seg" style="margin:4px 0 12px">{#each [['auto', 'online'], ['away', 'away'], ['dnd', 'dnd']] as const as [v, l]}<button class:on={(S.settings.presence ?? 'auto') === v} onclick={() => { setting({ presence: v }); setPresence(v === 'auto' ? 'on' : v) }}>{t(l)}</button>{/each}</div>
          {:else}<button class="row it" onclick={() => (page = k)}><span class="ic"><I size={20} /></span><b class="grow">{t(l)}</b><Next size={18} /></button>{/if}
        {/each}
        <p class="dim small ver">{t('app')} · {t('version', { v: S.version })}</p>
      {:else if page === 'profile'}
        <button class="av" onclick={() => pick?.click()} aria-label={t('add_photo')}><Avatar id={S.me} name={f.name} src={f.avatar} size={112} /><span><Camera size={18} /></span></button>
        {#if f.avatar}<button class="btn plain" onclick={() => (f.avatar = '')}>{t('remove')}</button>{/if}
        <input type="file" accept="image/*" hidden bind:this={pick} onchange={async (e) => { const x = e.currentTarget.files?.[0]; if (x) try { f.avatar = await avatarFrom(x) } catch (y) { fail(y) } }} />
        <label>{t('your_name')}<input class="field" bind:value={f.name} maxlength="60" dir="auto" /></label><label>{t('status')}<input class="field" bind:value={f.status} maxlength="100" dir="auto" placeholder={t('status_hint')} /></label><label>{t('about')}<textarea class="field" rows="3" bind:value={f.about} maxlength="300" dir="auto"></textarea></label>
        <button class="btn" disabled={!dirty || !f.name.trim()} onclick={save}>{t('save')}</button>
      {:else if page === 'devices'}
        {#each me?.devices ?? [] as d (d.id)}{@const I = plat(d.platform)}<div class="row"><span class="ic"><I size={20} /></span><span class="grow"><b class="cut" style="display:block" dir="auto">{d.name}</b><span class="dim small">{d.id === S.dev ? t('this_device') : d.online ? t('online') : t('last_seen', { t: d.seen ? ago(d.seen) : '…' })}</span></span>{#if S.main}<button class="btn plain sm" onclick={() => (S.modal = { kind: 'rename', dev: d.id, name: d.name })}>{t('rename')}</button>{#if d.id !== S.dev}<button class="ico" aria-label={t('remove_device')} onclick={() => (S.modal = { kind: 'confirm', text: t('remove_device_q', { n: d.name }), yes: t('remove_device'), bad: true, do: () => act('device.remove', { dev: d.id }) })}><X size={18} /></button>{/if}{/if}</div>{/each}
        {#if S.main}<button class="btn soft" onclick={() => (S.modal = { kind: 'link' })}><Plus size={19} />{t('add_device')}</button>{:else}<p class="dim">{t('main_only')}</p>{/if}
      {:else if page === 'security'}
        {#if S.main}<h3>{t('phrase')}</h3><p class="dim">{t('phrase_d')}</p><button class="btn soft" onclick={() => (S.modal = { kind: 'phrase' })}>{t('show_phrase')}</button>{/if}
        <h3>{t('team')}</h3><p class="dim">{t('team_d')}</p><input class="field" bind:value={team} dir="auto" aria-label={t('team')} /><button class="btn soft" disabled={!net || team.trim() === net.team} onclick={async () => { if (await act('net.team', { key: team })) { toast(t('done')); loadNet() } }}>{t('save')}</button>
      {:else if page === 'network'}
        <p class="dim">{t('net_d')}</p>
        {#if net}<h3>{t('my_address')}</h3>{#each net.addrs as a}<code dir="ltr">{a}:{net.port}</code>{/each}
          <div class="add"><input class="field" bind:value={addr} dir="ltr" placeholder="192.168.1.20" aria-label={t('add_address')} /><button class="btn soft" disabled={!addr.trim()} onclick={async () => { if (await act('net.add', { addr })) { addr = ''; loadNet() } }}><Plus size={18} /></button></div>
          <button class="btn soft" disabled={scanning} onclick={scan}><Radar size={19} />{t(scanning ? 'scanning' : 'scan')}</button>
          <h3>{t('connected_n')} ({num(net.conns.length)})</h3>{#each net.conns as x (x.dev)}<div class="row"><Avatar id={x.user} name={people.get(x.user)?.name} src={people.get(x.user)?.avatar} size={34} /><b class="grow cut" dir="auto">{nameOf(x.user)}</b><span class="dim small" dir="ltr">{x.addr}</span></div>{/each}
          <div style="height:10px"></div>{@render sw('courier', t('courier'), t('courier_d'))}{#if net.carrying}<p class="dim small">{t('carrying', { n: net.carrying, s: bytes(net.carryBytes) })}</p>{/if}
          <h3>{t('up_limit')}</h3><div class="seg">{#each [0, 1024, 5120, 20480] as v}<button class:on={(S.settings.upKbps ?? 0) === v} onclick={() => setting({ upKbps: v })}>{v ? rate(v * 1024) : t('unlimited')}</button>{/each}</div>{/if}
      {:else if page === 'storage'}
        {#if sto}<div class="row"><b class="grow">{t('st_db')} ({num(sto.messages)})</b><span class="dim">{bytes(sto.db)}</span></div><div class="row"><b class="grow">{t('st_files')}</b><span class="dim">{bytes(sto.files)}</span></div><button class="btn soft" onclick={async () => { await act('storage.clear'); sto = await act('storage') }}>{t('st_clear')}</button><p class="dim small">{t('st_clear_d')}</p><h3>{t('st_dir')}</h3><code dir="ltr">{sto.downloads}</code>{/if}
        <h3>{t('auto_dl')}</h3><div class="seg">{#each [0, 1, 10, 50] as v}<button class:on={S.settings.autoMb === v} onclick={() => setting({ autoMb: v })}>{v ? bytes(v * 1048576) : t('off')}</button>{/each}</div>
      {:else if page === 'look'}
        <h3>{t('language')}</h3><div class="seg">{#each [['fa', 'فارسی'], ['en', 'English']] as [v, l]}<button class:on={lang() === v} onclick={() => setting({ lang: v })}>{l}</button>{/each}</div>
        <h3>{t('theme')}</h3><div class="seg">{#each ['auto', 'light', 'dark'] as const as v}<button class:on={(S.settings.theme ?? 'auto') === v} onclick={() => setting({ theme: v })}>{t(v)}</button>{/each}</div>
        <h3>{t('accent')}</h3><div class="dots">{#each Object.entries(dots) as [k, v]}<button class:on={(S.settings.accent ?? 'teal') === k} style="background:{v}" onclick={() => setting({ accent: k })} aria-label={k}></button>{/each}</div>
        <h3>{t('text_size')}</h3><input type="range" min="13" max="20" step="1" value={S.settings.fs ?? 15} oninput={(e) => (S.settings.fs = +e.currentTarget.value)} onchange={(e) => setting({ fs: +e.currentTarget.value })} aria-label={t('text_size')} />
        {@render sw('wallpaper', t('wallpaper'))}{#if !S.narrow}{@render sw('sendEnter', t('enter_sends'))}{/if}
      {:else}{@render sw('notify', t('notif_on'))}{@render sw('preview', t('preview'))}{@render sw('sound', t('sound'))}{#if typeof S.settings.autostart === 'boolean'}{@render sw('autostart', t('autostart'), t('autostart_d'))}{/if}{/if}
    </div>{/key}
  </div>
</aside>

<style>
  aside { height: 100%; display: flex; flex-direction: column; background: var(--side); padding-top: env(safe-area-inset-top); } header { display: flex; align-items: center; gap: 6px; height: 64px; padding-inline: 14px 12px; font-size: 1.08em; } header b { padding-inline-start: 6px; } .bd { flex: 1; } .pg { display: grid; gap: 6px; padding: 4px 16px 30px; max-width: 620px; margin: 0 auto; justify-items: stretch; }
  .row { padding-inline: 8px; } .row > :global(svg:last-child) { color: var(--faint); flex: none; } .ic { width: 40px; height: 40px; border-radius: 13px; background: var(--acc-soft); color: var(--acc); display: grid; place-items: center; flex: none; } .it b { font-weight: 560; } .it small { display: block; color: var(--dim); } .ver { text-align: center; padding-top: 18px; }
  h3 { font-size: 0.93em; font-weight: 660; margin-top: 18px; } p { line-height: 1.6; } label { display: grid; gap: 5px; font-weight: 560; font-size: 0.93em; margin-top: 6px; } label .field { font-weight: 400; font-size: var(--fs); } .btn { margin-top: 8px; } .sm { margin: 0; min-height: 34px; padding: 4px 10px; font-size: 0.9em; }
  .av { position: relative; justify-self: center; } .av > span:last-child { position: absolute; inset-block-end: 2px; inset-inline-end: 2px; width: 38px; height: 38px; border-radius: 50%; display: grid; place-items: center; background: var(--acc); color: var(--acc-ink); border: 3px solid var(--side); }
  code { display: block; padding: 9px 14px; border-radius: 12px; background: var(--hover); user-select: text; overflow-wrap: anywhere; font: 0.94em ui-monospace, monospace; } .add { display: flex; gap: 8px; margin-top: 8px; } .add .btn { margin: 0; } .dots { display: flex; gap: 12px; } .dots button { width: 38px; height: 38px; border-radius: 50%; transition: 0.2s var(--ease); } .dots .on { box-shadow: 0 0 0 3px var(--side), 0 0 0 6px var(--acc); } input[type='range'] { accent-color: var(--acc); width: 100%; }
</style>
