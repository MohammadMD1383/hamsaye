import { lang, num, people, S, t } from './store.svelte'

const esc = (s: string) => s.replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[c]!)

/** Turns message text into safe HTML: everything is escaped first, then a few known marks are styled. */
export function rich(src: string, mentions: string[] = []): string {
  const kept: string[] = []
  const keep = (h: string) => `\u0001${kept.push(h) - 1}\u0002`
  let s = src.replace(/[\u0001\u0002]/g, '')
  s = s.replace(/```(?:[\w+-]*\n)?([\s\S]+?)```/g, (_, c) => keep(`<pre dir="ltr">${esc(c.replace(/\n$/, ''))}</pre>`))
  s = s.replace(/`([^`\n]+)`/g, (_, c) => keep(`<code>${esc(c)}</code>`))
  s = s.replace(/\b(https?:\/\/[^\s<>"'`]+[^\s<>"'`.,;:!?)\]}»])/g, (u) => keep(`<a href="${esc(u)}" target="_blank" rel="noopener noreferrer" dir="ltr">${esc(u)}</a>`))
  s = esc(s)
  s = s.replace(/\*\*(\S(?:[\s\S]*?\S)?)\*\*/g, '<b>$1</b>')
  s = s.replace(/~~(\S(?:[\s\S]*?\S)?)~~/g, '<s>$1</s>')
  s = s.replace(/\|\|(\S(?:[\s\S]*?\S)?)\|\|/g, '<span class="spoiler" role="button" tabindex="0">$1</span>')
  s = s.replace(/(^|[\s(])_(\S(?:[^_\n]*?\S)?)_(?=$|[\s.,!?):;])/g, '$1<i>$2</i>')
  s = s.replace(/(^|\n)&gt; ?([^\n]*(?:\n&gt; ?[^\n]*)*)/g, (_, a, q) => `${a}<blockquote>${q.replace(/\n&gt; ?/g, '\n')}</blockquote>`)
  for (const m of mentions) {
    const n = m === 'all' ? 'all' : people.get(m)?.name
    if (n) s = s.split('@' + esc(n)).join(`<span class="mention${m === S.me || m === 'all' ? ' me' : ''}" data-user="${esc(m)}">@${esc(n)}</span>`)
  }
  return s.replace(/\u0001(\d+)\u0002/g, (_, i) => kept[+i])
}
export const plain = (s: string) => s.replace(/```|\*\*|~~|\|\||`/g, '').replace(/\n+/g, ' ')

const emoji = /^(?:\p{Extended_Pictographic}(?:\uFE0F|\u200D\p{Extended_Pictographic}|\p{Emoji_Modifier})*|\p{Regional_Indicator}{2}|\s){1,12}$/u
export const onlyEmoji = (s: string) => s.length < 24 && emoji.test(s.trim()) && s.trim().length > 0

export function bytes(n: number) {
  const f = lang() === 'fa'
  const u = f ? ['بایت', 'کیلوبایت', 'مگابایت', 'گیگابایت', 'ترابایت'] : ['B', 'KB', 'MB', 'GB', 'TB']
  let i = 0
  while (n >= 1024 && i < 4) {
    n /= 1024
    i++
  }
  return `${num(+n.toFixed(n < 10 && i > 0 ? 1 : 0))} ${u[i]}`
}
const loc = () => (lang() === 'fa' ? 'fa-IR' : navigator.language.startsWith('en') ? navigator.language : 'en-GB')
export const clock = (ts: number) => new Intl.DateTimeFormat(loc(), { hour: '2-digit', minute: '2-digit' }).format(ts)
export const full = (ts: number) => new Intl.DateTimeFormat(loc(), { dateStyle: 'medium', timeStyle: 'short' }).format(ts)
export const dayKey = (ts: number) => new Date(ts).toDateString()
export function day(ts: number) {
  const d = new Date()
  if (dayKey(ts) === d.toDateString()) return t('today')
  if (dayKey(ts) === new Date(+d - 86_400_000).toDateString()) return t('yesterday')
  const y = new Date(ts).getFullYear() === d.getFullYear()
  return new Intl.DateTimeFormat(loc(), { weekday: y ? 'long' : undefined, day: 'numeric', month: 'long', year: y ? undefined : 'numeric' }).format(ts)
}
export function brief(ts: number) {
  if (!ts) return ''
  if (dayKey(ts) === new Date().toDateString()) return clock(ts)
  if (Date.now() - ts < 6 * 86_400_000) return new Intl.DateTimeFormat(loc(), { weekday: 'short' }).format(ts)
  return new Intl.DateTimeFormat(loc(), { day: 'numeric', month: 'short' }).format(ts)
}
export function ago(ts: number) {
  const m = Math.floor((Date.now() - ts) / 60_000)
  return m < 1 ? t('just_now') : m < 60 ? t('min_ago', { n: m }) : dayKey(ts) === new Date().toDateString() ? clock(ts) : `${day(ts)}`
}
export function dur(s: number) {
  s = Math.max(0, Math.round(s))
  const p = (n: number) => n.toString().padStart(2, '0')
  const v = s >= 3600 ? `${Math.floor(s / 3600)}:${p(Math.floor(s / 60) % 60)}:${p(s % 60)}` : `${Math.floor(s / 60)}:${p(s % 60)}`
  return lang() === 'fa' ? v.replace(/\d/g, (d) => '۰۱۲۳۴۵۶۷۸۹'[+d]) : v
}
/** One line that stands for a message in lists and quotes. */
export function gist(m: any): string {
  if (!m) return ''
  if (m.deleted) return t('deleted_msg')
  if (m.sys) return sysText(m)
  if (m.call) return callText(m)
  const f = m.files?.[0]
  const mime = f?.mime ?? m.mime ?? ''
  const voice = f?.voice ?? m.voice
  const name = f?.name ?? m.file
  const icon = voice ? `🎤 ${t('voice')}` : mime.startsWith('image/') ? `🖼 ${t('photo')}` : mime.startsWith('video/') ? `🎬 ${t('video')}` : name ? `📎 ${name}` : ''
  const poll = m.poll?.q ?? (typeof m.poll === 'string' ? m.poll : '')
  if (poll) return `📊 ${poll}`
  return m.text ? (icon ? icon.split(' ')[0] + ' ' : '') + plain(m.text) : icon
}
export function callText(m: any) {
  return m.call.dur ? t('call_ended', { t: dur(m.call.dur) }) : m.user === S.me ? t('no_answer') : t('missed')
}
/** Isolated, so a Latin name does not flip a Persian sentence and the other way round. */
const who = (u: string) => (u === S.me ? t('you') : `\u2068${people.get(u)?.name ?? '…'}\u2069`)
export const ttlName = (s: number) => (s === 3600 ? t('h1') : s === 86400 ? t('d1') : s === 604800 ? t('w1') : s === 2592000 ? t('mo1') : dur(s))
export function sysText(m: any): string {
  const e = m.sys
  const a = who(m.user)
  switch (e.t) {
    case 'create': return t(e.kind === 'channel' ? 'sys_create_c' : e.kind === 'public' ? 'sys_create_p' : 'sys_create', { a })
    case 'add': return t('sys_add', { a, b: e.users.map(who).join(lang() === 'fa' ? '، ' : ', ') })
    case 'remove': return t('sys_remove', { a, b: who(e.user) })
    case 'join': return t('sys_join', { a })
    case 'leave': return t('sys_leave', { a })
    case 'role': return e.role === 'member' ? t('sys_role_member', { a, b: who(e.user) }) : t('sys_role', { a, b: who(e.user), c: t(e.role) })
    case 'meta': return e.name ? t('sys_name', { a, b: e.name }) : e.ttl != null ? (e.ttl ? t('sys_ttl', { a, b: ttlName(e.ttl) }) : t('sys_ttl_off', { a })) : e.about != null ? t('sys_about', { a }) : t('sys_photo', { a })
  }
  return ''
}
export const hue = (id: string) => (parseInt(id.slice(0, 6) || '0', 16) * 137) % 360

export const rate = (n: number) => bytes(n) + t('per_s')
