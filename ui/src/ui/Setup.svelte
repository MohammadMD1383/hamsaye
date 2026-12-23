<script lang="ts">
  import { fly, fade } from 'svelte/transition'
  import { ArrowLeft, ArrowRight, Camera, KeyRound, MonitorSmartphone, UserPlus } from '@lucide/svelte'
  import { call } from '../lib/api'
  import { avatarFrom } from '../lib/media'
  import { fail, isRtl, S, setting, lang, t } from '../lib/store.svelte'
  let step = $state<'start' | 'new' | 'link' | 'restore'>('start')
  let name = $state(''), avatar = $state(''), code = $state(''), addr = $state(''), words = $state('')
  let busy = $state(false)
  let pick: HTMLInputElement | undefined = $state()
  async function go(m: string, p: object) {
    busy = true
    try {
      await call(m, p)
      location.reload()
    } catch (e) {
      fail(e)
      busy = false
    }
  }
  function submit(e: Event) {
    e.preventDefault()
    if (step === 'new') go('setup.new', { name, avatar })
    if (step === 'link') go('setup.link', { code, addr })
    if (step === 'restore') go('setup.restore', { words })
  }
  const shape = (v: string) => {
    const c = v.toUpperCase().replace(/[^A-Z0-9]/g, '').slice(0, 8)
    return c.length > 4 ? c.slice(0, 4) + '-' + c.slice(4) : c
  }
  const lit = [0, 3, 4, 7, 9, 10, 13]
</script>

<main>
  <section class="art" aria-hidden="true">
    <div class="street">
      {#each [5, 7, 4, 6] as h, b}
        <div class="house" style="--h:{h};--d:{b * 110}ms">
          {#each Array(h * 2) as _, i}<i class:lit={lit.includes((i * 5 + b * 3) % 14)} style="animation-delay:{((i * 7 + b * 13) % 23) * 260}ms"></i>{/each}
        </div>
      {/each}
    </div>
  </section>
  <section class="card">
    <button class="lang" onclick={() => setting({ lang: lang() === 'fa' ? 'en' : 'fa' })}>{lang() === 'fa' ? 'English' : 'فارسی'}</button>
    {#key step}
      <form onsubmit={submit} in:fly={{ x: step === 'start' ? -30 : isRtl() ? -30 : 30, duration: 320, delay: 80 }} out:fade={{ duration: 70 }}>
        {#if step === 'start'}
          <h1>{t('app')}</h1>
          <p class="lead">{t('tagline')}</p>
          {#if S.removed}<p class="gone"><b>{t('removed_t')}</b><br />{t('removed_d')}</p>{/if}
          <div class="opts">
            {#each [['new', UserPlus, 'im_new', 'im_new_d'], ['link', MonitorSmartphone, 'link_this', 'link_this_d'], ['restore', KeyRound, 'restore', 'restore_d']] as const as [k, I, a, b], i}
              <button type="button" class="opt" class:main={i === 0} style="animation-delay:{140 + i * 70}ms" onclick={() => (step = k)}><I size={24} /><span class="grow"><b>{t(a)}</b><small>{t(b)}</small></span>{#if isRtl()}<ArrowLeft size={18} />{:else}<ArrowRight size={18} />{/if}</button>
            {/each}
          </div>
        {:else}
          <h1 class="h2">{step === 'new' ? t('your_name') : step === 'link' ? t('enter_code') : t('words')}</h1>
          <p class="lead">{step === 'new' ? t('name_hint') : step === 'link' ? t('enter_code_d') : t('words_d')}</p>
          {#if step === 'new'}
            <button type="button" class="pic" onclick={() => pick?.click()} aria-label={t('add_photo')}>{#if avatar}<img src={avatar} alt="" />{:else}<Camera size={28} />{/if}</button>
            <input type="file" accept="image/*" hidden bind:this={pick} onchange={async (e) => { const f = e.currentTarget.files?.[0]; if (f) try { avatar = await avatarFrom(f) } catch (x) { fail(x) } }} />
            <!-- svelte-ignore a11y_autofocus -->
            <input class="field" bind:value={name} maxlength="60" autofocus dir="auto" placeholder={t('your_name')} aria-label={t('your_name')} />
          {:else if step === 'link'}
            <!-- svelte-ignore a11y_autofocus -->
            <input class="field code" value={code} oninput={(e) => (code = e.currentTarget.value = shape(e.currentTarget.value))} autofocus dir="ltr" placeholder="ABCD-2345" autocomplete="off" autocapitalize="characters" aria-label={t('enter_code')} />
            <input class="field" bind:value={addr} dir="ltr" placeholder={t('address_opt')} aria-label={t('address_opt')} />
            {#if busy}<p class="dim small wait">{t('linking')}</p>{/if}
          {:else}
            <!-- svelte-ignore a11y_autofocus -->
            <textarea class="field" rows="5" bind:value={words} dir="ltr" autofocus spellcheck="false" aria-label={t('words')}></textarea>
          {/if}
          <div class="acts"><button type="button" class="btn plain" onclick={() => (step = 'start')} disabled={busy}>{t('back')}</button><button class="btn" disabled={busy || (step === 'new' && !name.trim()) || (step === 'link' && code.length < 9) || (step === 'restore' && words.trim().split(/\s+/).length < 24)}>{t('next')}</button></div>
        {/if}
      </form>
    {/key}
  </section>
</main>

<style>
  main { height: 100%; display: grid; grid-template-columns: 1.1fr 1fr; }
  .art { background: #0a3c44; position: relative; overflow: hidden; }
  .street { position: absolute; inset: auto 0 0; display: flex; align-items: flex-end; justify-content: center; gap: 14px; padding: 0 6%; }
  .house { flex: 1; max-width: 170px; display: grid; grid-template-columns: 1fr 1fr; gap: 16%; row-gap: 22px; padding: 30px 14% 0; border-radius: 90px 90px 0 0; background: #115761; height: calc(var(--h) * 88px); align-content: start; animation: rise 0.9s var(--ease) backwards; animation-delay: var(--d); }
  .house:nth-child(even) { background: #0d4a53; border-radius: 26px 26px 0 0; }
  .house i { aspect-ratio: 3/4; border-radius: 40% 40% 4px 4px; background: #0a3c44; }
  .house i.lit { background: #f0b04a; animation: glow 6s ease-in-out infinite; }
  @keyframes rise { from { transform: translateY(70%); } }
  @keyframes glow { 0%, 72%, 100% { background: #f0b04a; } 80%, 92% { background: #1a5b63; } }
  .card { position: relative; display: grid; align-content: center; padding: 40px clamp(24px, 7vw, 90px); overflow: auto; background: var(--side); }
  form { grid-area: 1/1; display: grid; gap: 14px; max-width: 430px; }
  .card { grid-template-columns: 1fr; }
  h1 { font-size: clamp(2.3em, 5vw, 3.4em); font-weight: 800; line-height: 1.15; }
  h1.h2 { font-size: 1.9em; }
  .lead { color: var(--dim); font-size: 1.07em; max-width: 36ch; margin-bottom: 8px; }
  .opts { display: grid; gap: 10px; }
  .opt { display: flex; align-items: center; gap: 16px; padding: 15px 18px; border-radius: 18px; background: var(--surface); border: 1.5px solid var(--line); transition: border-color 0.2s, transform 0.25s var(--ease); animation: up 0.5s var(--ease) backwards; }
  .opt > :global(svg:first-child) { color: var(--acc); flex: none; }
  .opt:hover { border-color: var(--acc); transform: translateY(-2px); }
  .opt b, .opt small { display: block; } .opt small { color: var(--dim); font-size: 0.88em; }
  .opt.main { background: var(--acc); color: var(--acc-ink); border-color: transparent; }
  .opt.main small, .opt.main > :global(svg) { color: inherit; opacity: 0.88; }
  @keyframes up { from { opacity: 0; transform: translateY(18px); } }
  .pic { width: 92px; height: 92px; border-radius: 50%; background: var(--acc-soft); color: var(--acc); display: grid; place-items: center; overflow: hidden; }
  .pic img { width: 100%; height: 100%; object-fit: cover; }
  .code { font-size: 1.7em; font-weight: 700; letter-spacing: 0.14em; text-align: center; }
  .acts { display: flex; justify-content: space-between; margin-top: 8px; }
  .lang { position: absolute; inset-block-start: calc(18px + env(safe-area-inset-top)); inset-inline-end: 22px; color: var(--dim); font-weight: 600; padding: 6px 12px; border-radius: 10px; }
  .lang:hover { background: var(--hover); }
  .gone { padding: 12px 16px; border-radius: 14px; background: color-mix(in srgb, var(--bad) 12%, transparent); }
  .wait { animation: blink 1.4s infinite alternate; } @keyframes blink { to { opacity: 0.45; } }
  @media (max-width: 860px) { main { grid-template-columns: 1fr; grid-template-rows: 28% 1fr; } .house { height: calc(var(--h) * 26px); row-gap: 12px; padding-top: 16px; max-width: 90px; } .card { align-content: start; padding-top: 56px; } }
</style>
