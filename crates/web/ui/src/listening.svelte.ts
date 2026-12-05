// The listening session lives here, not in the card: the card disappears for a moment when one
// status poll comes back without audio, and that must not stop listening. Logging out stops it
// from the Pi's side (the WebSocket closes with 4001).
import { Listener, type Stats, type Stop } from './listen'

class Listening {
  listener = $state<Listener | null>(null)
  stats = $state<Stats | null>(null)
  stopped = $state<Stop | null>(null)
  /** "rx1", "tx2"…; right empty is mono. */
  left = $state('')
  right = $state('')

  async start() {
    this.stopped = null
    this.stats = null
    const l = new Listener(
      [this.left, this.right].filter(Boolean),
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
