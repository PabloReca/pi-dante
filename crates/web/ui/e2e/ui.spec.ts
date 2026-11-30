import { expect, test, type Page } from '@playwright/test'

const base = () => ({
  system: {
    model: 'Raspberry Pi 5 Model B Rev 1.1', hostname: 'pi', kernel: '6.18', uptime_s: 90061, load: [0.1, 0.1, 0.1],
    cores: [10, 20, 30, 40], cpu_mhz: 2400, memory: { used: 236 * 2 ** 20, total: 4 * 2 ** 30 },
    disk: { used: 9 * 2 ** 30, total: 58 * 2 ** 30 }, temperature_c: 39.5, fan_rpm: 3000, power_w: 1.8,
    throttled: { undervoltage: false, frequency_capped: false, throttled: false, hot: false, since_boot: false },
    network: [{ name: 'eth0', up: true, mbps: 1000, address: '10.0.0.5', rx_bps: 2.5e6, tx_bps: 2500, errors: 0 }],
  },
  audio: {
    name: 'pi-dante', version: '0.2.0', mode: 'loopback', sample_rate: 48000, latency_ms: 10, clock_ready: true, uptime_s: 3700,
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

async function open(page: Page, change: (s: ReturnType<typeof base>) => void = () => {}) {
  const state = base()
  change(state)
  const sent: any[] = []
  await page.route('**/api/state', (r) => r.fulfill({ json: state }))
  await page.route('**/api/control', (r) => {
    const body = r.request().postDataJSON()
    sent.push(body)
    if (body.cmd === 'subscribe') state.audio.rx[body.rx - 1].source = { channel: body.channel, device: body.device, state: 'searching' }
    if (body.cmd === 'unsubscribe') delete state.audio.rx[body.rx - 1].source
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
  await page.goto('/')
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible()
  return { state, sent }
}

test('shows status', async ({ page }) => {
  await open(page)
  await expect(page.getByText('Locked')).toBeVisible()
  await expect(page.getByText('39.5 °C')).toBeVisible()
  await expect(page.getByText('1.8 W')).toBeVisible()
  await expect(page.getByText('1.5 µs')).toBeVisible()
  await expect(page.getByText('00:1d:c1:01:02:03', { exact: true })).toBeVisible()
  await expect(page.getByText('1 d 1 h')).toBeVisible()
  await expect(page.getByRole('meter', { name: 'Input RX 1 level' })).toHaveAttribute('aria-valuenow', '-12.3')
  await expect(page.getByText('Receiving', { exact: true })).toBeVisible()
})

test('a lost leader is not shown as locked', async ({ page }) => {
  await open(page, (s) => (s.clock.port_state = 'Listening'))
  await expect(page.getByText('No clock')).toBeVisible()
  await expect(page.getByText('Listening: no leader found')).toBeVisible()
  await expect(page.getByText('Locked')).toBeHidden()
})

test('leading counts as having a clock', async ({ page }) => {
  await open(page, (s) => (s.clock.port_state = 'Master'))
  await expect(page.getByText('Locked')).toBeVisible()
  await expect(page.getByText('Leading')).toBeVisible()
})

test('nothing can be changed before logging in', async ({ page }) => {
  const { sent } = await open(page)
  await expect(page.getByLabel('Source RX 1')).toBeDisabled()
  await expect(page.getByLabel('Mode', { exact: true })).toBeDisabled()
  await expect(page.getByRole('button', { name: 'Restart audio' })).toBeDisabled()
  expect(sent).toEqual([])
})

test('log in, change a source and log out', async ({ page }) => {
  const { sent } = await open(page)
  await page.getByRole('button', { name: 'Log in' }).click()
  await page.getByLabel('Password').fill('wrong one')
  await page.getByRole('dialog').getByRole('button', { name: 'Log in' }).click()
  await expect(page.getByText('Wrong password.')).toBeVisible()
  await page.getByLabel('Password').fill('correct horse')
  await page.getByRole('dialog').getByRole('button', { name: 'Log in' }).click()
  await expect(page.getByRole('dialog')).toBeHidden()

  const rx2 = page.getByLabel('Source RX 2')
  await rx2.selectOption({ label: 'mixer · Vocals <b>' })
  await expect(page.getByText('Searching')).toBeVisible()
  await expect(rx2).toBeEnabled()
  await page.getByLabel('Source RX 1').selectOption({ label: 'None' })
  await expect.poll(() => sent).toEqual([
    { cmd: 'subscribe', rx: 2, channel: 'Vocals <b>', device: 'mixer' },
    { cmd: 'unsubscribe', rx: 1 },
  ])
  await page.getByRole('button', { name: 'Log out' }).click()
  await expect(rx2).toBeDisabled()
})

test('an open list is not disturbed by updates', async ({ page }) => {
  await open(page, (s) => (s.auth.logged_in = true))
  const handle = await page.getByLabel('Source RX 1').elementHandle()
  await page.getByLabel('Source RX 1').focus()
  await page.waitForTimeout(1500)
  expect(await handle!.evaluate((e) => e.isConnected && e === document.activeElement)).toBe(true)
})

test('mode changes ask first', async ({ page }) => {
  const { sent } = await open(page, (s) => (s.auth.logged_in = true))
  const mode = page.getByLabel('Mode', { exact: true })
  page.once('dialog', (d) => d.dismiss())
  await mode.selectOption('tone')
  await expect(mode).toHaveValue('loopback')
  expect(sent).toEqual([])
  page.once('dialog', (d) => d.accept())
  await mode.selectOption('tone')
  await expect.poll(() => sent).toEqual([{ cmd: 'set_mode', mode: 'tone' }])
})

test('a source that left the network is still shown', async ({ page }) => {
  await open(page, (s) => {
    s.audio.devices = []
    s.audio.rx[0].source.state = 'searching'
  })
  await expect(page.getByLabel('Source RX 1')).toHaveValue(JSON.stringify(['mixer', '01']))
})

test('problems are visible', async ({ page }) => {
  await open(page, (s) => {
    s.audio = null
    s.clock = null
    s.auth.password_set = false
    s.system.throttled.undervoltage = true
  })
  await expect(page.getByText('The audio service is not running.')).toBeVisible()
  await expect(page.getByText('The clock service is not running.')).toBeVisible()
  await expect(page.getByText('Low supply voltage')).toBeVisible()
  await expect(page.getByText('sudo pi-dante set-password')).toBeVisible()
  await expect(page.getByRole('button', { name: 'Log in' })).toBeHidden()
})

test('reports a lost connection and recovers', async ({ page }) => {
  await open(page)
  await page.route('**/api/state', (r) => r.abort())
  await expect(page.getByText('No connection to the Raspberry Pi.')).toBeVisible()
  await page.unroute('**/api/state')
  await page.route('**/api/state', (r) => r.fulfill({ json: base() }))
  await expect(page.getByText('No connection to the Raspberry Pi.')).toBeHidden()
})

test('USB streams', async ({ page }) => {
  await open(page, (s) => {
    s.audio.mode = 'usb'
    s.audio.usb = {
      capture: { open: true, active: true, drift_ppm: -12.34, resyncs: 1, xruns: 7 },
      playback: { open: false, active: false, drift_ppm: 0, resyncs: 0, xruns: 0 },
    }
  })
  await expect(page.getByText('-12.3 ppm')).toBeVisible()
  await expect(page.getByText('Not available')).toBeVisible()
  await expect(page.locator('dt:has-text("Dropouts") + dd').first()).toHaveText('7')
})

for (const [width, name] of [[360, 'phone'], [1280, 'desktop']] as const) {
  test(`fits a ${name} screen`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 })
    await open(page, (s) => (s.auth.logged_in = true))
    expect(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth)).toBeLessThanOrEqual(0)
    await page.screenshot({ path: `test-results/${name}.png`, fullPage: true })
  })
}

test.describe('Spanish', () => {
  test.use({ locale: 'es-ES' })
  test('follows the browser language', async ({ page }) => {
    await open(page)
    await expect(page.getByText('Entradas desde la red')).toBeVisible()
    await expect(page.getByText('39,5 °C')).toBeVisible()
  })
})
