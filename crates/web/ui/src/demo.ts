// Fake device for `pnpm demo`: the UI without a Raspberry Pi. Not part of the build.
import type { Channel, History, State } from './api'

const name = (i: number) => String(i + 1).padStart(2, '0')
const devices = [
  { name: 'WING', channels: Array.from({ length: 48 }, (_, i) => name(i)) },
  { name: 'DVS-Pablo', channels: ['01', '02'] },
]
let tone = false
let toneDbfs = -9
let toneChannels: number[] = Array.from({ length: 16 }, (_, i) => i + 1)
let counts = { rx: 24, tx: 16 }
let loggedIn = true
const sources = new Map<number, { channel: string; device: string; since: number }>([
  [0, { channel: '01', device: 'WING', since: 0 }],
  [1, { channel: '02', device: 'WING', since: 0 }],
])
const began = Date.now()

function level(i: number, t: number) {
  const v = -24 + 14 * Math.sin(t / 700 + i) + 6 * Math.sin(t / 130 + i * 3)
  return v < -50 ? null : Math.min(v, -0.5)
}

function state(): State {
  const t = Date.now()
  const rx: Channel[] = Array.from({ length: counts.rx }, (_, i) => {
    const s = sources.get(i)
    const receiving = !!s && t - s.since > 1500
    return {
      name: name(i),
      peak_db: receiving ? level(i, t) : null,
      source: s && { channel: s.channel, device: s.device, state: receiving ? 'receiving' : 'connecting' },
    }
  })
  const tx: Channel[] = Array.from({ length: counts.tx }, (_, i) => ({ name: name(i), peak_db: tone && toneChannels.includes(i + 1) ? toneDbfs : level(i + 20, t) }))
  const stream = (active: boolean) => ({ open: true, active, drift_ppm: -3.2 + Math.sin(t / 5000), resyncs: 0, xruns: 0 })
  return {
    system: {
      model: 'Raspberry Pi 5 Model B Rev 1.1', hostname: 'pi-dante', kernel: '6.18.60+rpt-rpi-2712',
      uptime_s: 5400 + (t - began) / 1000, load: [0.3, 0.2, 0.2],
      cores: [0, 1, 2, 3].map((c) => 12 + 8 * Math.sin(t / 900 + c)), cpu_mhz: 2400,
      memory: { used: 310 * 2 ** 20, total: 4 * 2 ** 30 }, disk: { used: 9 * 2 ** 30, total: 58 * 2 ** 30 },
      temperature_c: 47 + Math.sin(t / 8000), fan_rpm: 0, power_w: 3.4,
      throttled: { undervoltage: false, frequency_capped: false, throttled: false, hot: false, since_boot: false },
      network: [{ name: 'eth0', up: true, mbps: 1000, address: '192.168.10.108', rx_bps: 3.1e6, tx_bps: 2.9e6, errors: 0 }],
    },
    audio: {
      name: 'pi-dante', max_channels: 64, max_usb_channels: 64, version: '0.5.0', tone: { on: tone, hz: 1000, dbfs: toneDbfs, channels: toneChannels.filter((c) => c <= counts.tx) }, sample_rate: 48000,
      latency_ms: 10, clock_ready: true, uptime_s: (t - began) / 1000, rx, tx,
      usb: { capture: stream(true), playback: stream(true) },
      devices,
    },
    clock: { port_state: 'Slave', identity: null, leader: [0, 29, 193, 1, 2, 3, 0, 0], offset: (120 + 80 * Math.sin(t / 300)) * 2 ** 32, delay: 11200 * 2 ** 32 },
    auth: { password_set: true, logged_in: loggedIn },
    version: '0.5.0',
  }
}

function control(b: any) {
  if (!loggedIn) throw Object.assign(new Error('log in first'), { status: 401 })
  if (b.cmd === 'subscribe') sources.set(b.rx - 1, { channel: b.channel, device: b.device, since: Date.now() })
  if (b.cmd === 'unsubscribe') sources.delete(b.rx - 1)
  if (b.cmd === 'set_tone') {
    tone = b.on
    if (b.channels) toneChannels = b.channels
    if (b.dbfs !== undefined) toneDbfs = b.dbfs
  }
  if (b.cmd === 'set_channels') {
    counts = { rx: b.rx, tx: b.tx }
    for (const k of [...sources.keys()]) if (k >= b.rx) sources.delete(k)
  }
  return {}
}

/** A plausible hour: busy cores, a warm board, a clock that settles, one USB dropout. */
function point(t: number) {
  const s = t / 1000
  const wave = (p: number, a: number) => a * Math.sin(s / p)
  const n = (a: number) => (Math.sin(s * 12.9898) * 43758.5453 % 1) * a
  const xruns = s % 3600 > 1800 ? 1 : 0
  return {
    t: Math.floor(s),
    cores: [0, 1, 2, 3].map((c) => Math.max(0, 14 + wave(40 + c * 7, 6) + n(4))),
    temperature_c: 47 + wave(600, 2) + n(0.3),
    power_w: 3.3 + wave(90, 0.3) + n(0.1),
    memory_used: 310 * 2 ** 20 + wave(800, 8 * 2 ** 20),
    rx_bps: 3.1e6 + wave(30, 2e5) + n(1e5),
    tx_bps: 2.9e6 + wave(25, 2e5) + n(1e5),
    undervoltage: false,
    offset_ns: wave(7, 120) + n(60),
    delay_ns: 11200 + wave(50, 300) + n(100),
    drift_in_ppm: -3.2 + wave(300, 1),
    drift_out_ppm: -3.1 + wave(310, 1),
    xruns,
    resyncs: xruns * 2,
  }
}

function history(since: number): History {
  const now = Math.floor(Date.now() / 1000)
  const pts: ReturnType<typeof point>[] = []
  for (let s = Math.max(since + 1, now - 3599); s <= now; s++) pts.push(point(s * 1000))
  const col = (k: string) => pts.map((p: any) => p[k])
  return {
    t: col('t'),
    cores: [0, 1, 2, 3].map((c) => pts.map((p) => p.cores[c])),
    temperature_c: col('temperature_c'),
    power_w: col('power_w'),
    memory_used: col('memory_used'),
    rx_bps: col('rx_bps'),
    tx_bps: col('tx_bps'),
    undervoltage: col('undervoltage'),
    offset_ns: col('offset_ns'),
    delay_ns: col('delay_ns'),
    drift_in_ppm: col('drift_in_ppm'),
    drift_out_ppm: col('drift_out_ppm'),
    xruns: col('xruns'),
    resyncs: col('resyncs'),
  }
}

/** Plausible log lines: start-up, the clock, now and then a USB hiccup. */
function logs(since: number, until: number) {
  const out = []
  const said = [
    ['clock', 'info', 'statime::port::slave', 'Measurement: offset -132 ns, delay 11.2 µs'],
    ['audio', 'info', 'pi_dante::usb', 'capture: drift -3.2 ppm, 0 resyncs, 0 dropouts'],
    ['web', 'info', 'pi_dante_web', 'GET /api/state 200'],
    ['audio', 'warn', 'pi_dante::usb', 'capture: host stopped sending'],
    ['clock', 'info', 'pi_dante_leader', '9 delay answers in the last 30 s'],
    ['audio', 'error', 'inferno_aoip::device_server::flows_tx', 'tx lag of 635 samples detected, or media clock jumped, dropout occurs!'],
  ] as const
  for (let t = Math.ceil(since / 7) * 7; t <= until; t += 7) {
    const i = (t / 7) % 23
    const [service, level, target, message] = said[i < 15 ? i % 3 : i < 21 ? 4 : i === 21 ? 3 : 5]
    out.push({ t: t + 0.123, service, level, target, message })
  }
  return { lines: out.slice(-1000), limit: 1000 }
}

export async function demo(path: string, body?: any) {
  await new Promise((r) => setTimeout(r, 60))
  if (path === '/api/state') return state()
  if (path === '/api/levels') {
    const a = state().audio!
    return { rx: a.rx.map((c) => c.peak_db), tx: a.tx.map((c) => c.peak_db) }
  }
  if (path.startsWith('/api/history')) return history(Number(new URL(path, location.href).searchParams.get('since') ?? 0))
  if (path === '/api/control') return control(body)
  if (path.startsWith('/api/logs')) {
    const q = new URL(path, location.href).searchParams
    return logs(Number(q.get('since') ?? 0), Number(q.get('until') ?? Date.now() / 1000))
  }
  if (path === '/api/login') {
    if (body.password !== 'demo1234') throw Object.assign(new Error('wrong password'), { status: 401 })
    loggedIn = true
  }
  if (path === '/api/logout') loggedIn = false
  return {}
}
