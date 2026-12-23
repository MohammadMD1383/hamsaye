type Pending = { ok: (v: any) => void; no: (e: Error) => void }

let ws: WebSocket | null = null
let n = 0
const waiting = new Map<number, Pending>()
let queue: string[] = []
let onEvent: (e: any) => void = () => {}
let onState: (up: boolean) => void = () => {}

export function connect(ev: typeof onEvent, st: typeof onState) {
  onEvent = ev
  onState = st
  open()
}

function open() {
  ws = new WebSocket(`ws://${location.host}/ws`)
  ws.onopen = () => {
    onState(true)
    queue.forEach((m) => ws!.send(m))
    queue = []
  }
  ws.onmessage = (m) => {
    const d = JSON.parse(m.data)
    if (d.ev) return onEvent(d)
    const p = waiting.get(d.id)
    waiting.delete(d.id)
    if (d.err !== undefined) p?.no(new Error(d.err))
    else p?.ok(d.ok)
  }
  ws.onclose = () => {
    onState(false)
    waiting.forEach((p) => p.no(new Error('offline')))
    waiting.clear()
    setTimeout(open, 700)
  }
}

export function call<T = any>(m: string, p: object = {}): Promise<T> {
  return new Promise((ok, no) => {
    const id = ++n
    waiting.set(id, { ok, no })
    const s = JSON.stringify({ id, m, p })
    if (ws?.readyState === 1) ws.send(s)
    else queue.push(s)
  })
}

export function upload(f: Blob, name: string, mime: string, progress?: (p: number) => void): Promise<any> {
  return new Promise((ok, no) => {
    const x = new XMLHttpRequest()
    x.open('POST', `/upload?name=${encodeURIComponent(name)}&mime=${encodeURIComponent(mime)}`)
    x.upload.onprogress = (e) => e.lengthComputable && progress?.(e.loaded / e.total)
    x.onload = () => (x.status === 200 ? ok(JSON.parse(x.responseText)) : no(new Error(x.responseText || 'upload failed')))
    x.onerror = () => no(new Error('offline'))
    x.send(f)
  })
}

export const fileUrl = (root: string, dl = false) => `/file/${root}${dl ? '?dl=1' : ''}`
