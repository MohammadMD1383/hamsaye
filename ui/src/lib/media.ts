import { upload } from './api'
import type { FileRef } from './store.svelte'

function draw(src: CanvasImageSource, w: number, h: number, max: number, q: number, square = false) {
  const c = document.createElement('canvas')
  const x = c.getContext('2d')!
  if (square) {
    c.width = c.height = max
    const m = Math.min(w, h)
    x.drawImage(src, (w - m) / 2, (h - m) / 2, m, m, 0, 0, max, max)
  } else {
    const k = Math.min(1, max / Math.max(w, h))
    c.width = Math.max(1, Math.round(w * k))
    c.height = Math.max(1, Math.round(h * k))
    x.drawImage(src, 0, 0, c.width, c.height)
  }
  return c.toDataURL('image/jpeg', q)
}
function image(url: string) {
  return new Promise<HTMLImageElement>((ok, no) => {
    const i = new Image()
    i.onload = () => ok(i)
    i.onerror = () => no(new Error('bad image'))
    i.src = url
  })
}
export async function avatarFrom(f: Blob): Promise<string> {
  const u = URL.createObjectURL(f)
  try {
    const i = await image(u)
    for (const [s, q] of [[256, 0.85], [256, 0.6], [160, 0.6]]) {
      const d = draw(i, i.naturalWidth, i.naturalHeight, s, q, true)
      if (d.length < 85_000) return d
    }
    throw new Error('bad image')
  } finally {
    URL.revokeObjectURL(u)
  }
}
/** Size and tiny preview, so receivers see a picture before the file arrives. */
export async function describe(url: string, mime: string): Promise<Partial<FileRef>> {
  try {
    if (mime.startsWith('image/')) {
      const i = await image(url)
      return { w: i.naturalWidth, h: i.naturalHeight, thumb: draw(i, i.naturalWidth, i.naturalHeight, 40, 0.5) }
    }
    if (mime.startsWith('video/')) {
      const v = document.createElement('video')
      v.muted = true
      v.preload = 'auto'
      v.playsInline = true
      v.src = url
      await new Promise((ok, no) => {
        v.onloadeddata = ok
        v.onerror = no
        setTimeout(no, 5000)
      })
      v.currentTime = Math.min(0.5, (v.duration || 1) / 3)
      await new Promise((ok) => {
        v.onseeked = ok
        setTimeout(ok, 1500)
      })
      const r = { w: v.videoWidth, h: v.videoHeight, dur: isFinite(v.duration) ? v.duration : undefined, thumb: draw(v, v.videoWidth, v.videoHeight, 320, 0.55) }
      v.removeAttribute('src')
      v.load()
      if (r.thumb.length > 19_000) r.thumb = ''
      return r.thumb ? r : { ...r, thumb: undefined }
    }
  } catch {
    /* no preview is fine */
  }
  return {}
}
export async function send(f: Blob & { name?: string }, progress?: (p: number) => void): Promise<FileRef> {
  const u = URL.createObjectURL(f)
  try {
    const [d, r] = await Promise.all([describe(u, f.type), upload(f, f.name ?? 'file', f.type, progress)])
    return { ...r, ...d }
  } finally {
    URL.revokeObjectURL(u)
  }
}

let ac: AudioContext | null = null
const audio = () => (ac ??= new AudioContext())
export function chime() {
  try {
    const a = audio()
    if (a.state === 'suspended') return void a.resume()
    const g = a.createGain()
    g.connect(a.destination)
    g.gain.setValueAtTime(0.0001, a.currentTime)
    g.gain.exponentialRampToValueAtTime(0.09, a.currentTime + 0.015)
    g.gain.exponentialRampToValueAtTime(0.0001, a.currentTime + 0.5)
    for (const [f, d] of [[784, 0], [1175, 0.09]]) {
      const o = a.createOscillator()
      o.type = 'sine'
      o.frequency.value = f
      o.connect(g)
      o.start(a.currentTime + d)
      o.stop(a.currentTime + 0.55)
    }
  } catch {
    /* sound is optional */
  }
}
export function ringtone() {
  const id = setInterval(chime, 1600)
  chime()
  return () => clearInterval(id)
}

/** Records 16 kHz mono WAV. Every platform can play it, which is not true of the browser's own formats. */
export class Recorder {
  level = 0
  private parts: Float32Array[] = []
  private n = 0
  private ctx!: AudioContext
  private stream!: MediaStream
  private node!: ScriptProcessorNode
  private levels: number[] = []
  async start(onLevel: (l: number, sec: number) => void) {
    this.stream = await navigator.mediaDevices.getUserMedia({ audio: { echoCancellation: true, noiseSuppression: true, channelCount: 1 } })
    this.ctx = new AudioContext()
    const src = this.ctx.createMediaStreamSource(this.stream)
    this.node = this.ctx.createScriptProcessor(4096, 1, 1)
    this.node.onaudioprocess = (e) => {
      const d = e.inputBuffer.getChannelData(0).slice()
      this.parts.push(d)
      this.n += d.length
      let s = 0
      for (const x of d) s += x * x
      this.level = Math.min(1, Math.sqrt(s / d.length) * 6)
      this.levels.push(this.level)
      onLevel(this.level, this.n / this.ctx.sampleRate)
    }
    src.connect(this.node)
    this.node.connect(this.ctx.destination)
  }
  stop(): { blob: Blob; dur: number; wave: number[] } {
    const rate = this.ctx.sampleRate
    this.node.disconnect()
    this.stream.getTracks().forEach((t) => t.stop())
    this.ctx.close()
    const all = new Float32Array(this.n)
    let o = 0
    for (const p of this.parts) {
      all.set(p, o)
      o += p.length
    }
    const k = rate / 16000
    const len = Math.floor(all.length / k)
    const b = new DataView(new ArrayBuffer(44 + len * 2))
    const str = (i: number, s: string) => [...s].forEach((c, j) => b.setUint8(i + j, c.charCodeAt(0)))
    str(0, 'RIFF')
    b.setUint32(4, 36 + len * 2, true)
    str(8, 'WAVEfmt ')
    b.setUint32(16, 16, true)
    b.setUint16(20, 1, true)
    b.setUint16(22, 1, true)
    b.setUint32(24, 16000, true)
    b.setUint32(28, 32000, true)
    b.setUint16(32, 2, true)
    b.setUint16(34, 16, true)
    str(36, 'data')
    b.setUint32(40, len * 2, true)
    for (let i = 0; i < len; i++) {
      // average the samples that fall into one output sample, a simple low-pass
      const a = Math.floor(i * k)
      const z = Math.max(a + 1, Math.floor((i + 1) * k))
      let s = 0
      for (let j = a; j < z; j++) s += all[j] ?? 0
      b.setInt16(44 + i * 2, Math.max(-1, Math.min(1, s / (z - a))) * 32767, true)
    }
    const N = 48
    const top = Math.max(0.05, ...this.levels)
    const wave = Array.from({ length: N }, (_, i) => {
      const s = this.levels.slice(Math.floor((i * this.levels.length) / N), Math.max(Math.floor((i * this.levels.length) / N) + 1, Math.floor(((i + 1) * this.levels.length) / N)))
      return Math.round((s.reduce((a, x) => a + x, 0) / Math.max(1, s.length) / top) * 100)
    })
    return { blob: new Blob([b.buffer], { type: 'audio/wav' }), dur: this.n / rate, wave }
  }
}
