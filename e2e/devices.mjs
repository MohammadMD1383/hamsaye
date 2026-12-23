// One person, several devices; a courier between people who are never online together; the 24 words.
import { engine, finish, ok, until, window_ } from './lib.mjs'
const say = async (p, s) => { await p.fill('textarea[rows="1"]', s); await p.press('textarea[rows="1"]', 'Enter') }
const bubble = (p, s) => p.locator('.bub', { hasText: s })
const start = async (n, name, o) => { const e = await engine(n, { args: name ? ['--setup', name] : [] }); return [e, await window_(e, o)] }
const chat = (p, name) => p.locator('.list .chat', { hasText: name }).first()
const reopen = async (n, o) => start(n, null, o)

await finish(async () => {
  let [[le, lap], [re, reza], [ne, nima]] = await Promise.all([start('lap', 'Laleh'), start('reza', 'Reza', { dark: true }), start('nima', 'Nima')])
  const words = await lap.rpc('phrase')
  ok('the recovery phrase has 24 words', words.split(' ').length === 24)
  await lap.locator('nav button').nth(1).click()
  await until('people appear', async () => (await lap.locator('.list .row').count()) === 2)
  await lap.locator('.list .row', { hasText: 'Reza' }).click(); await say(lap, 'before the phone was linked')
  await chat(reza, 'Laleh').click(); await bubble(reza, 'before the phone').waitFor()

  // link a phone with the code shown on the laptop
  let [pe, phone] = await start('phone', null, { w: 390, h: 844, phone: true, dark: true })
  await lap.locator('.side header .ico').first().click(); await lap.locator('.pg .row').nth(1).click(); await lap.locator('.pg .btn.soft').click()
  await lap.waitForFunction(() => /^[A-Z0-9]{4}-[A-Z0-9]{4}$/.test(document.querySelector('.code')?.textContent ?? ''))
  await lap.waitForTimeout(300); await lap.shot('30-link-code')
  await phone.locator('.opt').nth(1).click(); await phone.fill('.field.code', await lap.locator('.code').innerText()); await phone.shot('31-link-phone'); await phone.locator('form .btn:not(.plain)').click()
  await phone.locator('.app').waitFor({ timeout: 20000 }); ok('the phone joins with the code')
  await until('old messages are on the phone', async () => (await chat(phone, 'Reza').count()) > 0)
  await chat(phone, 'Reza').click(); await bubble(phone, 'before the phone').waitFor()
  await lap.waitForTimeout(500); await lap.shot('32-devices'); await lap.keyboard.press('Escape').catch(() => {}); await lap.locator('.box header .ico').click().catch(() => {}); await lap.locator('.side header .ico').last().click()

  // the laptop goes off; the phone goes on alone; the laptop catches up from the phone while Reza is off
  await le.stop()
  await phone.fill('textarea[rows="1"]', 'written on the phone'); await phone.click('.go'); await bubble(reza, 'written on the phone').waitFor()
  await say(reza, 'answer while the laptop was off'); await bubble(phone, 'answer while').waitFor()
  await bubble(phone, 'written on the phone').locator('.tk.read').waitFor()
  await re.stop()
  ;[le, lap] = await reopen('lap')
  await until('the laptop catches up from the phone, sender offline', async () => { if (!(await lap.locator('.bub').count())) await chat(lap, 'Reza').click().catch(() => {}); return (await bubble(lap, 'answer while').count()) && (await bubble(lap, 'written on the phone').count()) })

  await bubble(lap, 'written on the phone').locator('.tk.read').waitFor(); ok('receipts travel between own devices')

  // courier: Reza is off, Laleh writes and goes off, Nima carries it to Reza
  await say(lap, 'carried by a neighbour')
  await until('a neighbour carries it', async () => (await nima.rpc('net')).carrying > 0)
  await lap.waitForTimeout(400); await lap.shot('33-courier-tick')
  await le.stop(); await pe.stop()
  ;[re, reza] = await reopen('reza', { dark: true })
  await chat(reza, 'Laleh').click(); await bubble(reza, 'carried by a neighbour').waitFor(); ok('Reza gets it with Laleh offline')
  ok('the neighbour cannot see it', !(await nima.rpc('chats')).some((c) => JSON.stringify(c).includes('carried by')))

  // all of Laleh's devices are lost: the 24 words bring the identity and the history back
  const [, fresh] = await start('fresh', null)
  await fresh.locator('.opt').nth(2).click(); await fresh.fill('textarea', words); await fresh.locator('form .btn:not(.plain)').click(); await fresh.waitForSelector('.app')
  await until('history comes back from the other side', async () => (await chat(fresh, 'Reza').count()) > 0)
  await chat(fresh, 'Reza').click(); await until('with the old messages', async () => (await bubble(fresh, 'answer while').count()) && (await bubble(fresh, 'before the phone').count()))
  await fresh.shot('34-restored')
})
