// Three people on one network: Sara (Persian, light), Ali (English, dark), Mina (phone).
import { execFileSync } from 'node:child_process'
import { join } from 'node:path'
import { engine, finish, ok, shots, until, window_ } from './lib.mjs'
const signUp = async (p, name, fa) => {
  const wantFa = await p.evaluate(() => document.documentElement.lang)
  if ((wantFa === 'fa') !== fa) await p.click('.lang')
  await p.click('.opt.main')
  await p.fill('form input.field', name)
  await p.click('form .btn:not(.plain)')
  await p.waitForSelector('.app')
}
const say = async (p, s) => { await p.fill('textarea[rows="1"]', s); await p.press('textarea[rows="1"]', 'Enter') }
const bubble = (p, s) => p.locator('.bub', { hasText: s })
const tab = (p, i) => p.locator('nav button').nth(i).click()

await finish(async () => {
  const [se, ae, me] = await Promise.all([engine('sara-pc'), engine('ali-pc'), engine('mina-phone')])
  const [sara, ali, mina] = await Promise.all([window_(se), window_(ae, { dark: true }), window_(me, { w: 390, h: 844, phone: true })])
  await sara.shot('01-setup'); await mina.shot('01-setup-phone')
  await Promise.all([signUp(sara, 'سارا محمدی', true), signUp(ali, 'Ali Rezaei', false), signUp(mina, 'مینا', true)])
  ok('three people set up')
  await sara.waitForTimeout(500); await sara.shot('02-empty')

  await tab(sara, 1)
  await until('Sara discovers Ali and Mina by herself', async () => (await sara.locator('.list .row').count()) === 2)
  await sara.shot('03-people')
  await sara.locator('.list .row', { hasText: 'Ali' }).click()
  await say(sara, 'سلام علی! گزارش فروش آماده شد؟ **فوری** است')
  await tab(ali, 0)
  await ali.locator('.list .chat', { hasText: 'سارا' }).click()
  await bubble(ali, 'گزارش فروش').waitFor()
  ok('Ali reads it', await ali.locator('.bub b', { hasText: 'فوری' }).count() > 0)
  await ali.locator('textarea[rows="1"]').pressSequentially('Yes, give me', { delay: 20 })
  await until('Sara sees typing', () => sara.locator('.sb.ty').count())
  await say(ali, 'Yes, give me two minutes. See https://example.com/report 🙂')
  await bubble(sara, 'two minutes').waitFor()
  await say(sara, '👍🎉')
  await sara.locator('.bub.big').waitFor(); ok('emoji-only message is large')

  // reply, react, edit
  await bubble(ali, 'گزارش فروش').click({ button: 'right' })
  await ali.waitForTimeout(250); await ali.shot('04-menu')
  await ali.locator('.menu button', { hasText: 'Reply' }).click()
  await say(ali, 'Sending it now')
  await bubble(sara, 'Sending it now').locator('.quote', { hasText: 'گزارش فروش' }).waitFor(); ok('reply shows the quote')
  await bubble(sara, 'Sending it now').dblclick({ position: { x: 5, y: 5 } })
  await ali.locator('.bub .r').first().waitFor(); ok('reaction arrives')
  await ali.press('textarea[rows="1"]', 'ArrowUp')
  await say(ali, 'Sending it right now')
  await bubble(sara, 'right now').waitFor(); ok('edit arrives')

  // files: a picture with preview, a big file, a voice note
  const png = join(se.dir, 'chart.png'), bin = join(ae.dir, 'plan.zip')
  execFileSync('ffmpeg', ['-v', 'error', '-f', 'lavfi', '-i', 'mandelbrot=s=1600x1000:start_scale=0.4', '-frames:v', '1', '-y', png])
  execFileSync('dd', ['if=/dev/urandom', `of=${bin}`, 'bs=1M', 'count=60', 'status=none'])
  await ali.setInputFiles('input[type=file][multiple]', bin)
  await ali.locator('.files .f').waitFor()
  await until('upload is ready', async () => !(await ali.locator('.go').isDisabled()))
  await say(ali, 'The plan')
  await bubble(sara, 'plan.zip').waitFor(); await sara.waitForTimeout(700)
  ok('a big file is offered, not pushed', /60/.test(await bubble(sara, 'plan.zip').innerText()) || /۶۰/.test(await bubble(sara, 'plan.zip').innerText()))
  await sara.shot('05-offer')
  await bubble(sara, 'plan.zip').locator('.dot').click()
  await until('60 MB file downloaded', async () => (await sara.rpc('chats')).length && (await sara.locator('.bub', { hasText: 'plan.zip' }).locator('.sz svg').count()) > 0, 30000)
  await sara.setInputFiles('input[type=file][multiple]', [png, png].slice(0, 1))
  await sara.locator('.files .f img').waitFor(); await sara.waitForTimeout(400); await sara.shot('06-attach')
  await until('picture ready', async () => !(await sara.locator('.go').isDisabled()))
  await say(sara, 'نمودار تازه')
  await until('picture opens by itself for Ali', () => ali.locator('.bub.media img.full').count())
  await ali.waitForTimeout(500); await ali.shot('07-chat-dark')
  await ali.locator('.bub.media .pic').click(); await ali.waitForTimeout(400); await ali.shot('08-viewer'); await ali.keyboard.press('Escape')
  await sara.click('.go.mic'); await sara.waitForTimeout(2300); await sara.shot('09-recording'); await sara.click('.go')
  await until('voice note arrives', () => ali.locator('.voice').count())
  await ali.locator('.voice .dot').click()
  await until('voice note plays', async () => /0:0[12]|1/.test(await ali.locator('.voice .t').innerText()))

  // group with a phone, a poll, a mention
  await tab(sara, 0)
  await sara.click('nav .new'); await sara.locator('.menu button').first().click()
  await sara.fill('.box input.field', 'تیم فروش'); await sara.locator('.box .row', { hasText: 'Ali' }).click(); await sara.locator('.box .row', { hasText: 'مینا' }).click()
  await sara.shot('10-new-group')
  await sara.locator('.box .btn').last().click()
  await sara.locator('section .nm', { hasText: 'تیم فروش' }).waitFor()
  await say(sara, 'همه خوش آمدید')
  await mina.locator('.chat', { hasText: 'تیم فروش' }).click()
  await bubble(mina, 'خوش آمدید').waitFor(); ok('group reaches the phone')
  await mina.waitForTimeout(400); await mina.fill('textarea[rows="1"]', 'ممنون سارا! فردا ساعت ۹ جلسه داریم؟'); await mina.click('.go')
  await sara.locator('.bar .ico').first().click(); await sara.locator('.menu button').last().click()
  await sara.fill('.box input.field >> nth=0', 'جلسه چه روزی باشد؟'); await sara.fill('.box input.field >> nth=1', 'شنبه'); await sara.fill('.box input.field >> nth=2', 'یکشنبه')
  await sara.waitForTimeout(250); await sara.shot('11-poll-form'); await sara.locator('.box footer .btn, .box .btn').last().click()
  await ali.locator('.list .chat', { hasText: 'تیم فروش' }).click(); await ali.locator('.poll .opt').first().click(); await mina.locator('.poll .opt').first().click(); await sara.locator('.poll .opt').nth(1).click()
  await until('votes add up everywhere', async () => /67|۶۷/.test(await sara.locator('.poll').innerText()))
  await ali.locator('textarea[rows="1"]').pressSequentially('Good idea @سا', { delay: 20 }); await ali.locator('.pop .row').first().waitFor(); await ali.waitForTimeout(200); await ali.shot('12-mention'); await ali.keyboard.press('Enter'); await ali.locator('textarea[rows="1"]').pressSequentially('!'); await ali.keyboard.press('Enter')
  await sara.locator('.men, .mention, [data-user]').first().waitFor(); ok('mention is linked')
  await sara.click('header .ttl'); await sara.waitForTimeout(500); await sara.shot('13-group-info'); await mina.waitForTimeout(300); await mina.shot('14-phone-chat')
  await mina.locator('section header .ico').first().click(); await mina.waitForTimeout(500); await mina.shot('15-phone-list')
  await sara.locator('.info header .ico').click()

  // delivery ticks and message info
  await sara.locator('.list .chat', { hasText: /^\s*A/ }).click()
  await sara.locator('.mine .meta svg').first().waitFor()

  // public room
  await sara.click('nav .new'); await sara.locator('.menu button').last().click(); await sara.fill('.box input.field', 'ناهار امروز'); await sara.locator('.box .btn').last().click()
  await sara.locator('section .nm', { hasText: 'ناهار' }).waitFor()
  await say(sara, 'امروز پیتزا؟')
  await tab(ali, 2); await until('Ali sees the public room', () => ali.locator('.list .row', { hasText: 'ناهار' }).count())
  await ali.shot('16-rooms'); await ali.locator('.list .row', { hasText: 'ناهار' }).click(); await bubble(ali, 'پیتزا').waitFor(); ok('joining a room brings its history')

  // call
  await sara.locator('.list .chat', { hasText: /^\s*A/ }).click()
  await sara.locator('section header .ico').nth(1).click()
  await ali.locator('.b.yes').waitFor(); await ali.waitForTimeout(500); await ali.shot('17-ringing'); await ali.click('.b.yes')
  await until('video call connects', async () => (await sara.locator('video.far.seen').count()) && (await sara.evaluate(() => document.querySelector('video.far').videoWidth)) > 0)
  await sara.waitForTimeout(1200); await sara.shot('18-call'); await sara.click('.b.no')
  await sara.locator('.call').first().waitFor(); ok('call is recorded in the chat')
  ok('call window closes for the other side', await ali.locator('.b.no').waitFor({ state: 'detached' }).then(() => true))

  // offline: Ali is off, Mina carries nothing for a direct chat with Ali but Sara's message waits and arrives
  await ae.stop(); await say(sara, 'وقتی برگشتی خبر بده')
  await sara.waitForTimeout(800); await sara.shot('19-waiting')
  // search and settings
  await sara.fill('#find', 'گزارش'); await until('search finds the message', () => sara.locator('.list .row').count()); await sara.waitForTimeout(300); await sara.shot('20-search'); await sara.press('#find', 'Escape')
  await sara.locator('.side header .ico').first().click(); await sara.waitForTimeout(400); await sara.shot('21-settings')
  for (const [i, n] of ['profile', 'devices', 'security', 'network', 'notifications', 'look', 'storage'].entries()) {
    await sara.locator('.pg .row').nth(i).click(); await sara.waitForTimeout(600); await sara.shot('22-set-' + n); await sara.locator('.layer header .ico').first().click(); await sara.waitForTimeout(320)
  }
})
