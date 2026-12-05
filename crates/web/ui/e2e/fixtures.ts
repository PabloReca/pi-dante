import { expect, type Page } from '@playwright/test'

export const base = () => ({
  system: {
    model: 'Raspberry Pi 5 Model B Rev 1.1', hostname: 'pi', kernel: '6.18', uptime_s: 90061, load: [0.1, 0.1, 0.1],
    cores: [10, 20, 30, 40], cpu_mhz: 2400, memory: { used: 236 * 2 ** 20, total: 4 * 2 ** 30 },
    disk: { used: 9 * 2 ** 30, total: 58 * 2 ** 30 }, temperature_c: 39.5, fan_rpm: 3000, power_w: 1.8,
    throttled: { undervoltage: false, frequency_capped: false, throttled: false, hot: false, since_boot: false },
    network: [{ name: 'eth0', up: true, mbps: 1000, address: '10.0.0.5', rx_bps: 2.5e6, tx_bps: 2500, errors: 0 }],
  },
  audio: {
    name: 'pi-dante', max_channels: 64, max_usb_channels: 64, version: '0.2.0', tone: { on: false, hz: 1000, dbfs: -9, channels: [1, 2] }, sample_rate: 48000, latency_ms: 10, clock_ready: true, uptime_s: 3700,
    rx: [
      { name: 'RX 1', peak_db: -12.3, source: { channel: '01', device: 'mixer', state: 'receiving' } },
      { name: 'RX 2', peak_db: null },
    ],
    tx: [{ name: 'TX 1', peak_db: -20 }, { name: 'TX 2', peak_db: null }],
    usb: null as object | null,
    devices: [{ name: 'mixer', channels: ['01', 'Vocals <b>'] }],
  } as any,
  clock: { port_state: 'Slave', identity: null, leader: [0, 29, 193, 1, 2, 3, 0, 0], offset: 1500 * 2 ** 32, delay: 900 * 2 ** 32 } as any,
  auth: { password_set: true, logged_in: false },
  version: '0.2.0',
})

export const now = 1_800_000_000
export const history = () => {
  const t = Array.from({ length: 120 }, (_, i) => now - 119 + i)
  const flat = (v: number | null) => t.map(() => v)
  return {
    t, cores: [flat(10), flat(20)], temperature_c: flat(40), power_w: flat(2), memory_used: flat(2 ** 28),
    rx_bps: flat(1e6), tx_bps: flat(2e6), undervoltage: t.map((_, i) => i === 50), offset_ns: flat(100),
    delay_ns: flat(900), drift_in_ppm: flat(-3), drift_out_ppm: flat(null), // Running counts: one dropout and two resyncs happen half-way.
    xruns: t.map((_, i) => (i < 60 ? 5 : 6)), resyncs: t.map((_, i) => (i < 60 ? 7 : 9)),
  }
}

export const logLines = () => [
  { t: now - 30, service: 'clock', level: 'info', target: 'pi_dante_leader', message: 'giving the clock' },
  { t: now - 20, service: 'audio', level: 'warn', target: 'pi_dante::usb', message: 'capture: host stopped sending' },
  { t: now - 10, service: 'audio', level: 'error', target: 'inferno_aoip::flows_tx', message: 'tx lag of 635 samples detected' },
]

export async function open(page: Page, change: (s: ReturnType<typeof base>) => void = () => {}, hash = '') {
  const state = base()
  change(state)
  const sent: any[] = []
  await page.route('**/api/state', (r) => r.fulfill({ json: state }))
  await page.route('**/api/control', (r) => {
    const body = r.request().postDataJSON()
    sent.push(body)
    if (body.cmd === 'subscribe') state.audio.rx[body.rx - 1].source = { channel: body.channel, device: body.device, state: 'searching' }
    if (body.cmd === 'unsubscribe') delete state.audio.rx[body.rx - 1].source
    if (body.cmd === 'set_tone') Object.assign(state.audio.tone, { on: body.on }, body.channels && { channels: body.channels }, body.dbfs !== undefined && { dbfs: body.dbfs })
    return r.fulfill({ json: {} })
  })
  await page.route('**/api/login', (r) => {
    if (r.request().postDataJSON().password !== 'correct horse') return r.fulfill({ status: 401, json: { error: 'wrong password' } })
    state.auth.logged_in = true
    return r.fulfill({ json: {} })
  })
  await page.route('**/api/logout', (r) => {
    state.auth.logged_in = false
    return r.fulfill({ json: {} })
  })
  await page.route('**/api/levels', (r) =>
    state.audio ? r.fulfill({ json: { rx: state.audio.rx.map((c: any) => c.peak_db), tx: state.audio.tx.map((c: any) => c.peak_db) } }) : r.fulfill({ status: 503, json: { error: 'down' } }),
  )
  await page.route('**/api/history*', (r) => r.fulfill({ json: history() }))
  await page.route('**/api/logs*', (r) => r.fulfill({ json: { limit: 1000, lines: logLines() } }))
  // The page must use its own dialogs, never the browser's.
  page.on('dialog', (d) => {
    throw new Error(`native dialog: ${d.message()}`)
  })
  await page.goto('/' + hash)
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible()
  return { state, sent }
}
