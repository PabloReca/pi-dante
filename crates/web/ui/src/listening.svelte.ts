// The listening session lives here, not in the card: the card disappears for a moment when one
// status poll comes back without audio, and that must not stop listening. Logging out stops it
// from the Pi's side (the WebSocket closes with 4001).
import { LATENCY_DEFAULT_MS, LATENCY_LIMIT_MS, LATENCY_MIN_MS, Listener, type Stats, type Stop } from './listen'

const KEY = 'pi-dante.monitor.maxLatencyMs'
const saved = Number(localStorage.getItem(KEY))

class Listening {
  listener = $state<Listener | null>(null)
  stats = $state<Stats | null>(null)
  stopped = $state<Stop | null>(null)
  /** "rx1", "tx2"…; right empty is mono. */
  left = $state('')
  right = $state('')
  /** Kept by this browser. */
  maxLatencyMs = $state(saved >= LATENCY_MIN_MS && saved <= LATENCY_LIMIT_MS ? saved : LATENCY_DEFAULT_MS)

  setMaxLatency(ms: number) {
    this.maxLatencyMs = Math.round(Math.min(LATENCY_LIMIT_MS, Math.max(LATENCY_MIN_MS, ms)))
    localStorage.setItem(KEY, String(this.maxLatencyMs))
  }

  async start() {
    this.stopped = null
    this.stats = null
    const l = new Listener(
      [this.left, this.right].filter(Boolean),
      this.maxLatencyMs,
      (s) => (this.stats = s),
      (why) => {
        this.listener = null
        this.stats = null
        this.stopped = why.reason === 'user' ? null : why
      },
    )
    this.listener = l
    try {
      await l.start()
    } catch (e) {
      l.stop({ reason: 'error', message: (e as Error).message })
    }
  }
}

export const listening = new Listening()
