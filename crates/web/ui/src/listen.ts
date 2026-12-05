// Listening to one or two channels of the Raspberry Pi in the browser.
//
// The page is plain HTTP, where AudioWorklet does not exist, so each 10 ms block from the
// WebSocket becomes an AudioBufferSourceNode scheduled right after the previous one. A small
// resampler follows the difference between the Pi's clock and the sound card's. See
// crates/control/src/monitor.rs for the frames and crates/web/src/monitor.rs for the messages.

/**
 * Maximum latency: the delay of what pi-dante controls (half the round trip, the buffer and one
 * block), not the computer's own output. Chosen in the card and kept by each browser: 200 ms
 * suits a cable at the venue; through Tailscale from home it needs more.
 */
export const LATENCY_DEFAULT_MS = 200
export const LATENCY_MIN_MS = 100
export const LATENCY_LIMIT_MS = 1000
const LATENCY_FOR_S = 3
const PINGS = 50
const PING_EVERY_MS = 30
/** The test waits for the audio to be playing, so the page's own start-up does not count. */
const TEST_AFTER_AUDIO_MS = 300
const RATE = 48000
const BLOCK_S = 480 / RATE
const START_BUFFER_S = 0.05
/** After a dropout the buffer grows by 20 ms; every 30 s without one it comes back by 10 ms. */
const SHRINK_AFTER_S = 30
/** Fraction of blocks lost (or 2 dropouts) within 5 s before warning about the bandwidth. */
const WARN_LOST = 0.02
const WARN_WINDOW_MS = 5000

export type Stop =
  | { reason: 'user' }
  | { reason: 'taken'; who: string; at: number }
  | { reason: 'network'; p95: number }
  | { reason: 'latency'; ms: number }
  | { reason: 'audio' }
  | { reason: 'logout' }
  | { reason: 'error'; message: string }

export interface Stats {
  testing: boolean
  /** Network and buffer, in ms. */
  latencyMs: number | null
  /** The computer's own output (sound card, Bluetooth...), in ms; null when not known. */
  outputMs: number | null
  kbps: number
  /** Within the last 5 s. */
  lost: number
  dropouts: number
  warning: boolean
}

/** Why listening is not possible in this browser, or null. */
export function unsupported(): 'safari' | 'browser' | null {
  const ua = navigator.userAgent
  if (/Safari\//.test(ua) && !/Chrome|Chromium|CriOS|FxiOS|Edg|Firefox|OPR/.test(ua)) return 'safari'
  if (typeof AudioContext === 'undefined' || !('outputLatency' in AudioContext.prototype)) return 'browser'
  return null
}

function p95(values: number[]) {
  const s = [...values].sort((a, b) => a - b)
  return s[Math.min(s.length - 1, Math.ceil(s.length * 0.95) - 1)]
}

/** Linear interpolation that keeps its place across blocks; a ratio of 1 copies exactly. */
class Resampler {
  private last: number[] = []
  private pos = 1

  run(input: Float32Array<ArrayBuffer>[], ratio: number): Float32Array<ArrayBuffer>[] {
    const n = input[0].length
    if (!this.last.length) this.last = input.map((c) => c[0])
    const count = Math.max(0, Math.floor((n - this.pos) / ratio) + 1)
    const out = input.map(() => new Float32Array(count))
    let pos = this.pos
    for (let k = 0; k < count; k++, pos += ratio) {
      const i = Math.floor(pos)
      const f = pos - i
      for (let c = 0; c < input.length; c++) {
        const a = i === 0 ? this.last[c] : input[c][i - 1]
        out[c][k] = f === 0 || i >= n ? a : a + (input[c][i] - a) * f
      }
    }
    this.pos = pos - n
    this.last = input.map((c) => c[n - 1])
    return out
  }
}

export class Listener {
  private ws: WebSocket | null = null
  private ctx: AudioContext | null = null
  private next = 0
  private target = START_BUFFER_S
  /** The most the buffer may grow to, so the latency stays under the maximum. */
  private maxBuffer = START_BUFFER_S
  /** What the buffer comes back to after dropouts. */
  private floor = START_BUFFER_S
  private ahead: number | null = null
  private blocks = 0
  private steady = 0
  private ratio = 1
  private resampler = new Resampler()
  private lastSeq: number | null = null
  private pings = new Map<number, number>()
  private rtts: number[] = []
  private pingId = 0
  private testStarted = false
  private testScheduled = false
  private testing = true
  private overSince: number | null = null
  private events: { t: number; lost: number; dropout: number; blocks: number; bytes: number }[] = []
  private timers: number[] = []
  private taken: { who: string; at: number } | null = null
  private refusal = ''
  private stopped = false

  constructor(
    private channels: string[],
    private maxLatencyMs: number,
    private onstats: (s: Stats) => void,
    private onstop: (s: Stop) => void,
  ) {}

  /** Call from a click: browsers only start sound after a gesture. */
  async start() {
    this.ctx = new AudioContext({ sampleRate: RATE, latencyHint: 'interactive' })
    await this.ctx.resume()
    const scheme = location.protocol === 'https:' ? 'wss' : 'ws'
    const ws = new WebSocket(`${scheme}://${location.host}/api/monitor?ch=${this.channels.join(',')}`)
    ws.binaryType = 'arraybuffer'
    this.ws = ws
    // Without audio (no clock yet, for example) the test still runs, a second after connecting.
    ws.onopen = () => this.timers.push(window.setTimeout(() => this.test(), 1000))
    ws.onmessage = (e) => (typeof e.data === 'string' ? this.text(e.data) : this.audio(e.data))
    ws.onclose = (e) => this.closed(e.code)
    this.timers.push(window.setInterval(() => this.report(), 250))
  }

  stop(why: Stop = { reason: 'user' }) {
    if (this.stopped) return
    this.stopped = true
    this.timers.forEach((t) => clearInterval(t))
    this.ws?.close()
    this.ctx?.close()
    this.onstop(why)
  }

  private test() {
    if (this.testStarted) return
    this.testStarted = true
    const send = () => {
      if (this.pingId >= PINGS) return
      this.ping()
      setTimeout(send, PING_EVERY_MS)
    }
    send()
    // Pings that never come back count as slow.
    this.timers.push(
      window.setTimeout(() => {
        if (this.testing) this.tested()
      }, PINGS * PING_EVERY_MS + 1500),
    )
  }

  private ping() {
    const id = this.pingId++
    this.pings.set(id, performance.now())
    this.ws?.send(JSON.stringify({ type: 'ping', id }))
  }

  private tested() {
    this.testing = false
    const all = [...this.rtts, ...Array(Math.max(0, PINGS - this.rtts.length)).fill(Infinity)]
    const worst = p95(all)
    // The network fits when half its slower round trips, the starting buffer and one block stay
    // under the maximum. The buffer starts larger on a network that varies (twice the spread
    // between the typical and the slower round trips) and may grow up to what the maximum allows.
    const fixed = worst / 2 + BLOCK_S * 1000
    if (fixed + START_BUFFER_S * 1000 > this.maxLatencyMs) return this.stop({ reason: 'network', p95: worst })
    const typical = [...this.rtts].sort((a, b) => a - b)[this.rtts.length >> 1] ?? worst
    this.maxBuffer = Math.max(START_BUFFER_S, (this.maxLatencyMs - fixed) / 1000 - 0.01)
    const before = this.target
    this.target = this.floor = Math.min(this.maxBuffer, START_BUFFER_S + (2 * (worst - typical)) / 1000)
    // A much larger buffer is made at once, with a moment of silence that counts as a dropout;
    // a little more is taken slowly, unheard.
    if (this.ctx && this.target - before >= 0.02 && this.next - this.ctx.currentTime < this.target) {
      this.next = this.ctx.currentTime + this.target
      this.events.push({ t: performance.now(), lost: 0, dropout: 1, blocks: 0, bytes: 0 })
    }
    this.rtts = this.rtts.slice(-5)
    this.timers.push(window.setInterval(() => this.ping(), 500))
  }

  private text(data: string) {
    const m = JSON.parse(data)
    if (m.type === 'pong' && this.pings.has(m.id)) {
      this.rtts.push(performance.now() - this.pings.get(m.id)!)
      this.pings.delete(m.id)
      if (this.testing && this.rtts.length >= PINGS) this.tested()
      else if (!this.testing) this.rtts = this.rtts.slice(-5)
    } else if (m.type === 'taken') {
      this.taken = { who: m.who, at: m.at }
    } else if (m.type === 'error') {
      this.refusal = m.message
    }
  }

  private closed(code: number) {
    if (code === 4002 && this.taken) this.stop({ reason: 'taken', ...this.taken })
    else if (code === 4001) this.stop({ reason: 'logout' })
    // 4003 with a message: the audio service could not be reached at all.
    else if (code === 4003 && !this.refusal) this.stop({ reason: 'audio' })
    else this.stop({ reason: 'error', message: this.refusal || `connection closed (${code})` })
  }

  private audio(buffer: ArrayBuffer) {
    const ctx = this.ctx
    if (!ctx || this.stopped) return
    const v = new DataView(buffer)
    const channels = v.getUint8(1)
    const flags = v.getUint8(2)
    const seq = v.getUint32(4, true)
    this.ws?.send(JSON.stringify({ type: 'ack', seq }))
    // Older than the last one (cannot happen over TCP, but never count it as a huge loss).
    if (this.lastSeq !== null && ((seq - this.lastSeq) | 0) <= 0) return
    const lost = (this.lastSeq === null ? 0 : (seq - this.lastSeq - 1) >>> 0) + (flags & 3 ? 1 : 0)
    this.lastSeq = seq
    const frames = (buffer.byteLength - 16) / 3 / channels
    const input = Array.from({ length: channels }, () => new Float32Array(frames))
    const bytes = new Uint8Array(buffer, 16)
    for (let i = 0, b = 0; i < frames; i++) {
      for (let c = 0; c < channels; c++, b += 3) {
        input[c][i] = ((bytes[b] | (bytes[b + 1] << 8) | (bytes[b + 2] << 24 >> 8)) / 8388608)
      }
    }
    const now = ctx.currentTime
    let dropout = 0
    if (this.next < now + 0.003) {
      // Nothing left to play: start again with the buffer full.
      if (this.ahead !== null) {
        dropout = 1
        this.target = Math.min(this.maxBuffer, this.target + 0.02)
      }
      this.steady = now
      this.next = now + this.target
      this.ahead = this.target
    }
    if (this.target > this.floor && now - this.steady > SHRINK_AFTER_S) {
      this.target = Math.max(this.floor, this.target - 0.01)
      this.steady = now
    }
    const ahead = this.next - now
    this.ahead = (this.ahead ?? ahead) * 0.98 + ahead * 0.02
    // What arrived together while starting is dropped, unheard, so the delay starts at its target.
    // Later, a burst of more than 60 ms (after the network stalled) is dropped too, so the delay
    // does not stay high; that is heard, so it counts as lost. Smaller differences are followed
    // slowly below.
    const starting = this.blocks++ < 20
    const skip = ahead > this.target + (starting ? 0.01 : 0.06)
    this.events.push({ t: performance.now(), lost: lost + (skip && !starting ? 1 : 0), dropout, blocks: 1 + lost, bytes: buffer.byteLength })
    if (skip) return
    // Follow the clock difference slowly, without touching the pitch audibly (0.05 %).
    const error = this.ahead - this.target
    if (Math.abs(error) > 0.008) this.ratio = 1 + Math.sign(error) * 0.0005
    else if (Math.abs(error) < 0.002) this.ratio = 1
    const out = this.resampler.run(input, this.ratio)
    if (!out[0].length) return
    const audio = ctx.createBuffer(channels, out[0].length, RATE)
    out.forEach((c, i) => audio.copyToChannel(c, i))
    const source = ctx.createBufferSource()
    source.buffer = audio
    source.connect(ctx.destination)
    source.start(this.next)
    this.next += out[0].length / RATE
    if (!this.testScheduled) {
      this.testScheduled = true
      this.timers.push(window.setTimeout(() => this.test(), TEST_AFTER_AUDIO_MS))
    }
  }

  private report() {
    const t = performance.now()
    this.events = this.events.filter((e) => t - e.t < WARN_WINDOW_MS)
    const sum = (k: 'lost' | 'dropout' | 'blocks' | 'bytes') => this.events.reduce((s, e) => s + e[k], 0)
    const rtt = this.rtts.length ? [...this.rtts].sort((a, b) => a - b)[this.rtts.length >> 1] : null
    const latencyMs = this.ahead === null || rtt === null ? null : (this.ahead + BLOCK_S) * 1000 + rtt / 2
    const ctx = this.ctx
    const output = ctx && 'outputLatency' in ctx ? (ctx.outputLatency + ctx.baseLatency) * 1000 : null
    const span = this.events.length ? Math.max(1000, t - this.events[0].t) : WARN_WINDOW_MS
    const blocks = sum('blocks')
    const stats: Stats = {
      testing: this.testing,
      latencyMs,
      outputMs: output,
      kbps: (sum('bytes') * 8) / span,
      lost: sum('lost'),
      dropouts: sum('dropout'),
      warning: (blocks > 0 && sum('lost') / blocks > WARN_LOST) || sum('dropout') >= 2,
    }
    this.onstats(stats)
    if (!this.testing && latencyMs !== null && latencyMs > this.maxLatencyMs) {
      this.overSince ??= t
      if (t - this.overSince > LATENCY_FOR_S * 1000) this.stop({ reason: 'latency', ms: latencyMs })
    } else {
      this.overSince = null
    }
  }
}
