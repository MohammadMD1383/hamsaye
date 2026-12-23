import { SvelteMap } from 'svelte/reactivity'
import { call, connect } from './api'
import { dicts, type Msg } from './i18n'
import { onSignal } from './call.svelte'
import { chime } from './media'

export type Person = { id: string; name: string; about: string; avatar: string; status: string; seen: number; on: string | null; me: boolean; verified: boolean; blocked: boolean; devices: any[] }
export type Chat = { id: string; kind: 'dm' | 'self' | 'group' | 'channel' | 'public'; peer: string; name: string; about: string; avatar: string; ttl: number; members: Record<string, string>; role?: string; left: boolean; last?: Message; ts: number; unread: number; mentions: number; pins: number; empty: boolean; pin?: any; mute?: any; arch?: boolean; gone?: any; draft?: string }
export type FileRef = { root: string; name: string; size: number; mime: string; w?: number; h?: number; dur?: number; thumb?: string; wave?: number[]; voice?: boolean; st?: Xfer }
export type Xfer = { s: 'have' | 'remote' | 'loading'; p?: number; bps?: number; src?: number; done?: number }
export type Message = { id: string; chat: string; ts: number; user: string; kind: 'msg' | 'sys'; text?: string; files?: FileRef[]; reply?: string; quoted?: any; fwd?: string; poll?: any; votes?: Record<string, number[]>; closed?: boolean; reactions?: Record<string, string[]>; edited?: number; pinned?: boolean; exp?: number; mentions?: string[]; rcpt?: { d: number; r: number; of: number; c: boolean }; sys?: any; call?: any; fresh?: boolean; deleted?: boolean }

export const S = $state({
  loaded: false, up: false, ready: false, removed: false, me: '', dev: '', main: false, canPick: false, drag: false, version: '', device: '',
  settings: {} as any,
  tab: 'chats' as 'chats' | 'people' | 'rooms',
  open: null as string | null,
  panel: null as null | 'settings' | 'info',
  modal: null as null | { kind: string; [k: string]: any },
  viewer: null as null | { list: FileRef[]; i: number },
  menu: null as null | { x: number; y: number; items: any[]; quick?: (e: string) => void },
  toast: null as null | { text: string; bad?: boolean },
  rooms: [] as any[],
  jump: null as null | { chat: string; id: string },
  narrow: false,
})
export const chats = new SvelteMap<string, Chat>()
export const people = new SvelteMap<string, Person>()
export const xfers = new SvelteMap<string, Xfer>()
export const typing = new SvelteMap<string, Record<string, number>>()

/** The part of the open conversation that is in memory. */
export const W = $state({ chat: '', list: [] as Message[], atEnd: true, atStart: false, busy: false, readTo: 0, firstNew: '' })

// ---- language ----
export const lang = () => {
  const l = S.settings.lang
  if (l && l !== 'auto') return l as string
  return navigator.language.startsWith('fa') ? 'fa' : 'en'
}
export const isRtl = () => lang() === 'fa'
export function t(k: Msg, v: Record<string, any> = {}): string {
  return (dicts[lang()] ?? dicts.en)[k].replace(/\{(\w)\}/g, (_, x) => (typeof v[x] === 'number' ? num(v[x]) : (v[x] ?? '')))
}
export const num = (n: number) => new Intl.NumberFormat(lang() === 'fa' ? 'fa-IR' : 'en').format(n)

export function fail(e: any) {
  const k = ('e_' + (e?.message ?? '')) as Msg
  toast(k in dicts.en ? t(k) : t('e_other', { e: e?.message ?? String(e) }), true)
}
let tt: any
export function toast(text: string, bad = false) {
  S.toast = { text, bad }
  clearTimeout(tt)
  tt = setTimeout(() => (S.toast = null), bad ? 5000 : 2200)
}
/** Runs an action and shows a readable message if it fails. */
export async function act(m: string, p: object = {}) {
  try {
    return await call(m, p)
  } catch (e) {
    fail(e)
    return undefined
  }
}

// ---- names ----
export const nameOf = (u: string) => (u === S.me ? t('you') : (people.get(u)?.name ?? u.slice(0, 6)))
export function chatName(c: Chat) {
  return c.kind === 'self' ? t('saved') : c.kind === 'dm' ? (people.get(c.peer)?.name ?? '…') : c.name
}
export const chatAvatar = (c: Chat) => (c.kind === 'dm' ? (people.get(c.peer)?.avatar ?? '') : c.avatar)
export const muted = (c: Chat) => c.mute === true || (typeof c.mute === 'number' && c.mute > Date.now())

// ---- start and events ----
async function load() {
  const d = await call('init')
  S.settings = d.settings
  S.ready = d.ready
  S.me = d.me
  S.dev = d.dev
  S.main = d.main
  S.canPick = d.canPick
  S.version = d.version
  S.device = d.device
  S.rooms = d.rooms
  setPeople(d.people)
  const ids = new Set(d.chats.map((c: Chat) => c.id))
  for (const k of chats.keys()) if (!ids.has(k)) chats.delete(k)
  for (const c of d.chats) chats.set(c.id, c)
  if (S.ready) for (const e of await call('ringing')) onSignal(e.user, e.dev, JSON.parse(e.data))
  // opened from a notification while the window was closed
  const want = /#chat=(.+)/.exec(location.hash)?.[1]
  if (want) {
    history.replaceState(null, '', location.pathname)
    if (chats.has(want)) openChat(want)
  }
  S.loaded = true
  if (S.open) reload()
  sendFocus()
}
export const start = () => {
  connect(onEvent, (up) => {
    S.up = up
    if (up) load()
  })
  const q = matchMedia('(max-width: 760px)')
  S.narrow = q.matches
  q.onchange = () => (S.narrow = q.matches)
  let idle: any
  const wake = () => {
    if (S.ready && S.settings.presence !== 'dnd') setPresence(document.hidden ? 'away' : 'on')
    clearTimeout(idle)
    idle = setTimeout(() => S.ready && S.settings.presence !== 'dnd' && setPresence('away'), 5 * 60_000)
  }
  for (const e of ['visibilitychange', 'pointerdown', 'keydown', 'focus']) addEventListener(e, wake, { passive: true, capture: true })
  for (const e of ['visibilitychange', 'focus', 'blur']) addEventListener(e, sendFocus, true)
}
let pres = ''
export function setPresence(v: string) {
  if (v === pres) return
  pres = v
  call('presence', { v }).catch(() => {})
}
export const watching = () => document.hasFocus() && !document.hidden
export function sendFocus() {
  call('focus', { chat: watching() ? S.open : null }).catch(() => {})
}
function setPeople(l: Person[]) {
  for (const p of l) people.set(p.id, p)
}
const later: Record<string, any> = {}
function soon(k: string, ms: number, f: () => void) {
  if (later[k]) return
  later[k] = setTimeout(() => {
    delete later[k]
    f()
  }, ms)
}

function onEvent(e: any) {
  switch (e.ev) {
    case 'people': return soon('people', 120, async () => S.ready && setPeople(await call('people')))
    case 'rooms': return soon('rooms', 120, async () => (S.rooms = await call('rooms')))
    case 'chat': {
      const ty = typing.get(e.chat.id), u = e.chat.last?.user
      if (ty?.[u]) {
        const { [u]: _, ...rest } = ty
        typing.set(e.chat.id, rest)
      }
      return void chats.set(e.chat.id, e.chat)
    }
    case 'touch': return void touch(e.chat, e.id)
    case 'marks': {
      if (e.chat === W.chat) soon('marks', 150, refresh)
      return soon('marks' + e.chat, 200, async () => chats.has(e.chat) && chats.set(e.chat, await call('chat', { chat: e.chat })))
    }
    case 'gone': {
      if (e.chat === W.chat) W.list = W.list.filter((m) => m.id !== e.id)
      return
    }
    case 'reload': return e.chat === W.chat ? void reload() : undefined
    case 'xfer': return void xfers.set(e.root, e.st)
    case 'typing': {
      const v = { ...(typing.get(e.chat) ?? {}) }
      if (e.on) v[e.user] = Date.now()
      else delete v[e.user]
      typing.set(e.chat, v)
      setTimeout(() => {
        const x = { ...(typing.get(e.chat) ?? {}) }
        if (x[e.user] && Date.now() - x[e.user] > 5500) {
          delete x[e.user]
          typing.set(e.chat, x)
        }
      }, 6000)
      return
    }
    case 'settings': return void (S.settings = e.settings)
    case 'signal': return onSignal(e.user, e.dev, JSON.parse(e.data))
    case 'notify': {
      if (S.settings.sound !== false) chime()
      if (!e.native && !watching() && 'Notification' in window && Notification.permission === 'granted') {
        const n = new Notification(e.title, { body: e.body, tag: e.chat, silent: true })
        n.onclick = () => {
          window.focus()
          openChat(e.chat)
        }
      }
      return
    }
    case 'open': return openChat(e.chat)
    case 'linked': {
      if (S.modal?.kind === 'link') S.modal = null
      return toast(t('device_linked', { n: e.name }))
    }
    case 'removed': {
      S.removed = true
      S.ready = false
      S.open = null
      return
    }
    case 'drag': return void (S.drag = e.on)
    case 'dropped': return S.open && dropped ? dropped(e.files) : e.files.length ? void (S.modal = { kind: 'forward', share: true, msgs: [{ text: '', files: e.files }] }) : undefined
    case 'resync': return void load()
  }
}
let dropped: ((f: FileRef[]) => void) | null = null
export const onDropped = (f: typeof dropped) => (dropped = f)

// ---- open conversation ----
const PAGE = 60
const keep = 320

async function touch(chat: string | undefined, id: string) {
  if (chat && chat !== W.chat) return
  const at = W.chat
  const m: Message | null = await call('message', { chat: at, id })
  if (at !== W.chat) return
  const i = W.list.findIndex((x) => x.id === id)
  if (!m || m.deleted) {
    if (i >= 0) W.list.splice(i, 1)
    return
  }
  if (i >= 0) {
    W.list[i] = m
    return
  }
  const last = W.list.at(-1)
  if (!W.atEnd && last && m.ts > last.ts) return
  if (!W.atStart && W.list.length && m.ts < W.list[0].ts) return
  m.fresh = Date.now() - m.ts < 15_000
  let k = W.list.length
  while (k > 0 && (W.list[k - 1].ts > m.ts || (W.list[k - 1].ts === m.ts && W.list[k - 1].id > m.id))) k--
  W.list.splice(k, 0, m)
}
async function refresh() {
  if (!W.list.length) return
  const chat = W.chat
  const tail = W.list.slice(-120)
  const l: Message[] = await call('messages', { chat, after: tail[0].ts - 1, limit: 200 })
  if (chat !== W.chat) return
  const by = new Map(l.map((m) => [m.id, m]))
  W.list.forEach((m, i) => {
    const n = by.get(m.id)
    if (n && JSON.stringify(n.rcpt) !== JSON.stringify(m.rcpt)) W.list[i].rcpt = n.rcpt
  })
}
export async function reload() {
  const chat = W.chat
  if (!chat) return
  const l = await call('messages', { chat, limit: PAGE })
  if (chat !== W.chat) return
  W.list = l
  W.atEnd = true
  W.atStart = l.length < PAGE
}
export async function openChat(id: string, msg?: string) {
  S.panel = S.narrow ? null : S.panel === 'settings' ? null : S.panel
  if (S.open !== id || msg) {
    const c = chats.get(id)
    S.open = id
    if (W.chat !== id) {
      W.chat = id
      W.list = []
      W.firstNew = ''
    }
    W.busy = true
    sendFocus()
    try {
      const l: Message[] = await call('messages', msg ? { chat: id, around: msg, limit: 40 } : { chat: id, limit: Math.min(200, Math.max(PAGE, (c?.unread ?? 0) + 20)) })
      if (S.open !== id) return
      W.list = l
      W.atStart = !msg && l.length < PAGE
      W.atEnd = !msg
      if (!msg && c?.unread) {
        const theirs = l.filter((m) => m.kind === 'msg' && m.user !== S.me)
        W.firstNew = theirs[Math.max(0, theirs.length - c.unread)]?.id ?? ''
      }
      S.jump = msg ? { chat: id, id: msg } : null
    } catch (e) {
      fail(e)
    } finally {
      W.busy = false
    }
  }
}
/** The phone's back button: closes what is on top. False means there was nothing left to close. */
;(window as any).hamsayeBack = () => {
  if (S.viewer) S.viewer = null
  else if (S.menu) S.menu = null
  else if (S.modal) S.modal = null
  else if (S.panel) S.panel = null
  else if (S.open) closeChat()
  else return false
  return true
}
;(window as any).hamsayeOpen = (chat: string) => S.ready && chats.has(chat) && (openChat(chat), true)
/** Something another app shared: choose who gets it. */
;(window as any).hamsayeShare = (m: { text: string; files: FileRef[] }) => S.ready && ((S.modal = { kind: 'forward', share: true, msgs: [m] }), true)
export const closeChat = () => {
  S.open = null
  S.panel = null
  W.chat = ''
  W.list = []
  sendFocus()
}
export async function older() {
  if (W.busy || W.atStart || !W.list.length) return false
  W.busy = true
  const chat = W.chat
  try {
    const l: Message[] = await call('messages', { chat, before: W.list[0].ts, limit: PAGE })
    if (chat !== W.chat) return false
    W.atStart = l.length < PAGE
    let all = [...l, ...W.list]
    if (all.length > keep) {
      all = all.slice(0, keep)
      W.atEnd = false
    }
    W.list = all
    return l.length > 0
  } finally {
    W.busy = false
  }
}
export async function newer() {
  if (W.busy || W.atEnd || !W.list.length) return
  W.busy = true
  const chat = W.chat
  try {
    const l: Message[] = await call('messages', { chat, after: W.list.at(-1)!.ts, limit: PAGE })
    if (chat !== W.chat) return
    W.atEnd = l.length < PAGE
    W.list = [...W.list, ...l].slice(-keep)
    if (W.list.length === keep) W.atStart = false
  } finally {
    W.busy = false
  }
}
export async function dm(user: string) {
  const id = await act('dm', { user })
  if (id) {
    const c = await call('chat', { chat: id })
    if (c) chats.set(id, c)
    S.tab = 'chats'
    openChat(id)
  }
}
export const stateSet = (key: string, val: any) => act('state.set', { key, val })
export const setting = (o: object) => {
  Object.assign(S.settings, o)
  return act('settings.set', o)
}
export const fileSt = (f: FileRef): Xfer => xfers.get(f.root) ?? f.st ?? { s: 'remote' }
