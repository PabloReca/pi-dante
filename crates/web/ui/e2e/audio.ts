import type { Page } from '@playwright/test'

/** The oscillator the tests listen to. */
export const HZ = 997
export const LEVEL = 10 ** (-9 / 20)

/** Records what reaches the speakers, both channels, before the page loads. */
export async function record(page: Page) {
  await page.addInitScript(() => {
    const w = window as any
    w.__rec = { L: [], R: [] }
    const connect = AudioNode.prototype.connect as any
    AudioNode.prototype.connect = function (this: AudioNode, dest: any, ...rest: any[]) {
      if (dest instanceof AudioDestinationNode) {
        const ctx = this.context as any
        if (!ctx.__in) {
          ctx.__in = ctx.createGain()
          ctx.__in.channelCount = 2
          ctx.__in.channelCountMode = 'explicit'
          const sp = ctx.createScriptProcessor(4096, 2, 2)
          sp.onaudioprocess = (e: AudioProcessingEvent) => {
            w.__rec.L.push(e.inputBuffer.getChannelData(0).slice())
            w.__rec.R.push(e.inputBuffer.getChannelData(1).slice())
          }
          connect.call(ctx.__in, sp)
          connect.call(sp, dest)
        }
        return connect.call(this, ctx.__in)
      }
      return connect.call(this, dest, ...rest)
    } as any
  })
}

/** Peak of each channel and samples that break the sine, after the start. */
export async function recorded(page: Page) {
  return page.evaluate(
    ({ hz, rate }) => {
      const w = window as any
      const join = (parts: Float32Array[]) => {
        const out = new Float32Array(parts.reduce((n, p) => n + p.length, 0))
        let o = 0
        for (const p of parts) out.set(p, o), (o += p.length)
        return out
      }
      const check = (x: Float32Array) => {
        const first = x.findIndex((v) => Math.abs(v) > 0.01)
        if (first < 0) return { peak: 0, seconds: 0, glitches: 0, at: [] as number[], all: [] as number[] }
        // Skip the start; stop before the last, still partly empty, buffer.
        const s = x.subarray(first + rate / 2, x.length - 8192)
        const k = 2 * Math.cos((2 * Math.PI * hz) / rate)
        let peak = 0
        for (const v of s) peak = Math.max(peak, Math.abs(v))
        const at: number[] = []
        for (let i = 1; i < s.length - 1; i++) if (Math.abs(s[i + 1] + s[i - 1] - k * s[i]) > peak * 1e-4 + 1e-6) at.push(i)
        return { peak, seconds: s.length / rate, glitches: at.length, at: at.slice(0, 5), all: at }
      }
      return { L: check(join(w.__rec.L)), R: check(join(w.__rec.R)) }
    },
    { hz: HZ, rate: 48000 },
  )
}


/**
 * Glitches that are not Chromium's own. Without a real sound card (CI runners, virtual machines)
 * Chromium skips 128-frame render quanta even with its own oscillator (measured 2026-12-05:
 * always a multiple of 128 frames apart). pi-dante's blocks are 480 frames, so its own glitches
 * would not fall on that grid (except by a 1 in 128 chance). Returns the positions off the grid.
 */
export function notChromiums(all: number[]) {
  const events = all.filter((v, i, a) => i === 0 || v - a[i - 1] > 3)
  return events.filter((v) => (v - events[0]) % 128 !== 0)
}
