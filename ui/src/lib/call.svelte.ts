import { call as rpc } from './api'
import { ringtone } from './media'
import { act, chats, dm, fail, people, S, t, toast } from './store.svelte'

/** One-to-one calls. Media flows directly between the two devices; the engine only carries the set-up messages. */
export const C = $state({
  id: '', user: '', dev: '', video: false, out: false,
  st: 'idle' as 'idle' | 'calling' | 'ringing' | 'connecting' | 'live',
  since: 0, mic: true, cam: false, screen: false,
  local: null as MediaStream | null, remote: null as MediaStream | null,
})
export const canCall = typeof RTCPeerConnection !== 'undefined' && !!navigator.mediaDevices
export const canShare = canCall && 'getDisplayMedia' in navigator.mediaDevices

let pc: RTCPeerConnection | null = null
let ring: (() => void) | null = null
let timer: any
let offer: any = null
let ice: RTCIceCandidateInit[] = []
let making = false

const say = (k: string, o: object = {}) => rpc('signal', { user: C.user, dev: C.dev || undefined, data: { k, id: C.id, ...o } })

function reset() {
  ring?.()
  ring = null
  clearTimeout(timer)
  pc?.close()
  pc = null
  C.local?.getTracks().forEach((x) => x.stop())
  Object.assign(C, { id: '', user: '', dev: '', st: 'idle', since: 0, mic: true, cam: false, screen: false, local: null, remote: null })
  offer = null
  ice = []
}
async function media(video: boolean) {
  try {
    return await navigator.mediaDevices.getUserMedia({ audio: { echoCancellation: true, noiseSuppression: true }, video: video ? { width: { ideal: 1280 }, height: { ideal: 720 } } : false })
  } catch (e) {
    if (video) return navigator.mediaDevices.getUserMedia({ audio: true })
    throw e
  }
}
function peer() {
  const p = new RTCPeerConnection({ iceServers: [] })
  const remote = new MediaStream()
  C.remote = remote
  p.ontrack = (e) => {
    remote.getTracks().filter((x) => x.kind === e.track.kind).forEach((x) => remote.removeTrack(x))
    remote.addTrack(e.track)
    C.remote = new MediaStream(remote.getTracks())
  }
  p.onicecandidate = (e) => e.candidate && say('ice', { c: e.candidate.toJSON() })
  p.onnegotiationneeded = async () => {
    if (C.st !== 'live') return
    making = true
    await p.setLocalDescription()
    say('desc', { sdp: p.localDescription })
    making = false
  }
  p.onconnectionstatechange = () => {
    if (p.connectionState === 'connected' && C.st !== 'live') {
      C.st = 'live'
      C.since = Date.now()
      clearTimeout(timer)
    }
    if (p.connectionState === 'failed') hangup()
  }
  return p
}

export async function startCall(user: string, video: boolean) {
  if (C.st !== 'idle') return
  if (!people.get(user)?.on) return toast(t('e_no_call', { n: people.get(user)?.name }), true)
  Object.assign(C, { id: crypto.randomUUID(), user, dev: '', video, out: true, st: 'calling', cam: video })
  try {
    C.local = await media(video)
    C.cam = C.local.getVideoTracks().length > 0
    pc = peer()
    C.local.getTracks().forEach((x) => pc!.addTrack(x, C.local!))
    await pc.setLocalDescription()
    if (!(await say('offer', { video, sdp: pc.localDescription }))) throw new Error('offline')
    ring = ringtone()
    timer = setTimeout(() => hangup(), 40_000)
  } catch (e: any) {
    reset()
    if (e?.name === 'NotAllowedError' || e?.name === 'NotFoundError') toast(t('e_mic'), true)
    else fail(e)
  }
}
export async function accept() {
  if (C.st !== 'ringing' || !offer) return
  ring?.()
  ring = null
  clearTimeout(timer)
  C.st = 'connecting'
  try {
    C.local = await media(C.video)
    C.cam = C.local.getVideoTracks().length > 0
    pc = peer()
    C.local.getTracks().forEach((x) => pc!.addTrack(x, C.local!))
    await pc.setRemoteDescription(offer)
    await pc.setLocalDescription()
    say('answer', { sdp: pc.localDescription })
    ice.forEach((c) => pc!.addIceCandidate(c).catch(() => {}))
    ice = []
    timer = setTimeout(() => C.st !== 'live' && hangup(), 20_000)
  } catch {
    toast(t('e_mic'), true)
    hangup()
  }
}
export function hangup() {
  if (C.st === 'idle') return
  say('end').catch(() => {})
  log()
  reset()
}
/** The caller writes one line into the conversation, so both sides see the call later. */
async function log() {
  if (!C.out) return
  const { user, video, since } = C
  const chat = await rpc('dm', { user })
  await act('send', { chat, msg: { call: { video, dur: since ? Math.round((Date.now() - since) / 1000) : 0 } } })
}
export function toggleMic() {
  C.mic = !C.mic
  C.local?.getAudioTracks().forEach((x) => (x.enabled = C.mic))
}
async function setVideo(track: MediaStreamTrack | null) {
  if (!pc || !C.local) return
  C.local.getVideoTracks().forEach((x) => {
    x.stop()
    C.local!.removeTrack(x)
  })
  const s = pc.getSenders().find((x) => x.track?.kind === 'video' || (x as any).wasVideo)
  if (track) C.local.addTrack(track)
  if (s) {
    ;(s as any).wasVideo = true
    await s.replaceTrack(track)
  } else if (track) pc.addTrack(track, C.local)
  C.local = new MediaStream(C.local.getTracks())
  say('video', { on: !!track })
}
export async function toggleCam() {
  try {
    if (C.cam || C.screen) {
      await setVideo(null)
      C.cam = C.screen = false
    } else {
      await setVideo((await navigator.mediaDevices.getUserMedia({ video: true })).getVideoTracks()[0])
      C.cam = true
    }
  } catch (e) {
    fail(e)
  }
}
export async function toggleScreen() {
  try {
    if (C.screen) {
      await setVideo(null)
      C.screen = false
      return
    }
    const x = (await navigator.mediaDevices.getDisplayMedia({ video: true })).getVideoTracks()[0]
    x.onended = () => C.screen && toggleScreen()
    await setVideo(x)
    C.screen = true
    C.cam = false
  } catch {
    /* the person closed the picker */
  }
}
export const R = $state({ video: true })

export async function onSignal(user: string, dev: string, d: any) {
  if (d.k === 'offer') {
    if (!canCall) return
    if (C.id === d.id) return
    if (C.st !== 'idle') return void rpc('signal', { user, dev, data: { k: 'busy', id: d.id } })
    Object.assign(C, { id: d.id, user, dev, video: d.video, out: false, st: 'ringing' })
    R.video = d.video
    offer = d.sdp
    ring = ringtone()
    timer = setTimeout(reset, 45_000)
    return
  }
  if (d.id !== C.id || user !== C.user) return
  if (d.k === 'answer' && C.st === 'calling' && pc) {
    ring?.()
    ring = null
    C.dev = dev
    C.st = 'connecting'
    // my other devices and theirs stop ringing
    rpc('signal', { user, data: { k: 'taken', id: C.id, by: dev } })
    await pc.setRemoteDescription(d.sdp)
    ice.forEach((c) => pc!.addIceCandidate(c).catch(() => {}))
    ice = []
  } else if (d.k === 'ice') {
    if (pc?.remoteDescription) pc.addIceCandidate(d.c).catch(() => {})
    else ice.push(d.c)
  } else if (d.k === 'desc' && pc) {
    if (d.sdp.type === 'offer' && (making || pc.signalingState !== 'stable') && C.out) return
    await pc.setRemoteDescription(d.sdp)
    if (d.sdp.type === 'offer') {
      await pc.setLocalDescription()
      say('desc', { sdp: pc.localDescription })
    }
  } else if (d.k === 'video') R.video = d.on
  else if (d.k === 'taken' && d.by !== S.dev) reset()
  else if (d.k === 'busy') {
    if (C.dev && C.dev !== dev) return
    toast(t('busy'))
    log()
    reset()
  } else if (d.k === 'end') {
    if (C.dev && C.dev !== dev) return
    log()
    reset()
  }
}
void chats
void dm
