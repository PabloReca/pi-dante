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

const now = 1_800_000_000
const history = () => {
  const t = Array.from({ length: 120 }, (_, i) => now - 119 + i)
  const flat = (v: number | null) => t.map(() => v)
  return {
    t, cores: [flat(10), flat(20)], temperature_c: flat(40), power_w: flat(2), memory_used: flat(2 ** 28),
    rx_bps: flat(1e6), tx_bps: flat(2e6), undervoltage: t.map((_, i) => i === 50), offset_ns: flat(100),
    delay_ns: flat(900), drift_in_ppm: flat(-3), drift_out_ppm: flat(null), // Running counts: one dropout and two resyncs happen half-way.
    xruns: t.map((_, i) => (i < 60 ? 5 : 6)), resyncs: t.map((_, i) => (i < 60 ? 7 : 9)),
  }
}

const logLines = () => [
  { t: now - 30, service: 'clock', level: 'info', target: 'pi_dante_leader', message: 'giving the clock' },
  { t: now - 20, service: 'audio', level: 'warn', target: 'pi_dante::usb', message: 'capture: host stopped sending' },
  { t: now - 10, service: 'audio', level: 'error', target: 'inferno_aoip::flows_tx', message: 'tx lag of 635 samples detected' },
]

async function open(page: Page, change: (s: ReturnType<typeof base>) => void = () => {}, hash = '') {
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

test('shows the audio status', async ({ page }) => {
  await open(page)
  await expect(page.getByText('Locked')).toBeVisible()
  await expect(page.getByRole('heading', { name: 'Outputs' })).toHaveCount(0)
  // The inputs and their levels live on the Meters tab, not here.
  await expect(page.getByRole('heading', { name: 'Inputs' })).toBeHidden()
  await expect(page.getByRole('meter')).toHaveCount(0)
})

test('meters are all in one row', async ({ page }) => {
  await open(page, (s) => {
    s.audio.rx = Array.from({ length: 20 }, (_, i) => ({ name: String(i + 1).padStart(2, '0'), peak_db: i ? null : -12.3 }))
    s.audio.tx = []
  }, '#meters')
  await expect(page.getByRole('meter', { name: 'Input 01 level' })).toHaveAttribute('aria-valuenow', '-12.3')
  await expect(page.getByRole('meter')).toHaveCount(20)
  await expect(page.getByRole('group', { name: /Inputs/ })).toHaveCount(1)
  await expect(page.getByRole('group', { name: 'Inputs 1–20' }).getByRole('meter')).toHaveCount(20)
  await expect(page.getByText('No channels.').filter({ visible: true })).toBeVisible()
})

test('meters show the peak and a clip light', async ({ page }) => {
  await open(page, (s) => {
    s.audio.rx = [{ name: '01', peak_db: -0.2 }, { name: '02', peak_db: -23.4 }]
  }, '#meters')
  const bank = page.getByRole('group', { name: 'Inputs 1–2' })
  await expect(bank.getByText('−0.2')).toBeVisible()
  await expect(bank.getByText('−23')).toBeVisible()
  await expect(bank.getByTitle('clip')).toHaveCount(2)
  await expect(bank.getByTitle('clip').first()).toHaveClass(/bg-\[#ff3b3b\]/)
  await expect(bank.getByTitle('clip').nth(1)).not.toHaveClass(/bg-\[#ff3b3b\]/)
})

test('shows the device health on the monitoring tab', async ({ page }) => {
  await open(page)
  await page.getByRole('tab', { name: 'Monitoring' }).click()
  await expect(page).toHaveURL(/#monitor$/)
  await expect(page.getByText('39.5 °C')).toBeVisible()
  await expect(page.getByText('1.8 W')).toBeVisible()
  await expect(page.getByText('1.5 µs')).toBeVisible()
  await expect(page.getByText('00:1d:c1:01:02:03', { exact: true })).toBeVisible()
  await expect(page.getByText('1 d 1 h')).toBeVisible()
  await expect(page.getByRole('meter', { name: 'Input RX 1 level' })).toBeHidden()
})

test('the tab survives a reload', async ({ page }) => {
  await open(page, () => {}, '#monitor')
  await expect(page.getByRole('tab', { name: 'Monitoring' })).toHaveAttribute('aria-selected', 'true')
  await page.reload()
  await expect(page.getByRole('tab', { name: 'Monitoring' })).toHaveAttribute('aria-selected', 'true')
  await page.getByRole('tab', { name: 'Meters' }).click()
  await expect(page).toHaveURL(/#meters$/)
  await expect(page.getByRole('meter', { name: 'Input RX 1 level' })).toBeVisible()
  await page.getByRole('tab', { name: 'Audio' }).click()
  await expect(page.getByRole('switch', { name: 'Oscillator' })).toBeVisible()
})

test('charts are drawn from the history', async ({ page }) => {
  await open(page, () => {}, '#monitor')
  const charts = page.getByRole('figure')
  await expect(charts).toHaveCount(9)
  await expect(page.getByRole('figure', { name: 'Clock offset' }).locator('canvas')).toBeVisible()
  await expect(page.getByRole('figure', { name: 'Clock offset' })).toContainText('100 ns')
  await expect(page.getByRole('figure', { name: 'USB dropouts and resyncs' })).toContainText('Dropouts 1')
  await expect(page.getByRole('figure', { name: 'USB dropouts and resyncs' })).toContainText('Resyncs 2')
  // A brief undervoltage within the range is flagged.
  await expect(page.locator('span').filter({ hasText: 'Low supply voltage' })).toBeVisible()
})

test('time picker: quick and absolute ranges', async ({ page }) => {
  await open(page, () => {}, '#monitor')
  const pick = page.getByRole('button', { name: /Last 15 minutes/ })
  await pick.click()
  const drop = page.getByRole('dialog', { name: 'Time range' })
  await drop.getByRole('button', { name: 'Last 5 minutes' }).click()
  await expect(drop).toBeHidden()
  await expect(page.getByRole('button', { name: /Last 5 minutes/ })).toBeVisible()

  await page.getByRole('button', { name: /Last 5 minutes/ }).click()
  const from = drop.getByLabel('From')
  const to = drop.getByLabel('To')
  const time = (s: number) => new Date(s * 1000).toLocaleTimeString('en-GB', { hour12: false })
  await from.fill('99:99')
  await drop.getByRole('button', { name: 'Apply time range' }).click()
  await expect(drop.getByRole('alert')).toHaveText('Write the time as HH:MM:SS.')
  await from.fill(time(now - 60))
  await to.fill(time(now - 120))
  await drop.getByRole('button', { name: 'Apply time range' }).click()
  await expect(drop.getByRole('alert')).toHaveText('"To" must be after "From".')
  await from.fill(time(now - 90))
  await to.fill(time(now - 30))
  await drop.getByRole('button', { name: 'Apply time range' }).click()
  await expect(page.getByRole('button', { name: `${time(now - 90)} – ${time(now - 30)}` })).toBeVisible()

  // Escape closes the panel; the live button comes back to the last 15 minutes.
  await page.getByRole('button', { name: `${time(now - 90)} – ${time(now - 30)}` }).click()
  await page.keyboard.press('Escape')
  await expect(drop).toBeHidden()
  await page.getByRole('button', { name: 'Back to the last 15 minutes' }).click()
  await expect(page.getByRole('button', { name: /Last 15 minutes/ })).toBeVisible()
})

test('dragging on a chart zooms in', async ({ page }) => {
  await open(page, () => {}, '#monitor')
  const plot = page.getByRole('figure', { name: 'Clock offset' }).locator('.u-over')
  const box = (await plot.boundingBox())!
  await page.mouse.move(box.x + box.width * 0.3, box.y + box.height / 2)
  await page.mouse.down()
  await page.mouse.move(box.x + box.width * 0.6, box.y + box.height / 2, { steps: 8 })
  await page.mouse.up()
  await expect(page.getByRole('button', { name: /\d\d:\d\d:\d\d – \d\d:\d\d:\d\d/ })).toBeVisible()
  await expect(page.getByRole('button', { name: 'Back to the last 15 minutes' })).toBeVisible()
})

test('a missing history is reported', async ({ page }) => {
  await page.route('**/api/history*', (r) => r.fulfill({ status: 500, json: { error: 'x' } }))
  await page.route('**/api/state', (r) => r.fulfill({ json: base() }))
  await page.goto('/#monitor')
  await expect(page.getByText('Cannot read the history from the Raspberry Pi.')).toBeVisible()
})

test('a lost leader is not shown as locked', async ({ page }) => {
  await open(page, (s) => (s.clock.port_state = 'Listening'), '#monitor')
  await expect(page.getByText('No clock')).toBeVisible()
  await expect(page.getByText('Listening: no leader found')).toBeVisible()
  await expect(page.getByText('Locked')).toBeHidden()
})

test('leading counts as having a clock', async ({ page }) => {
  await open(page, (s) => (s.clock.port_state = 'Master'), '#monitor')
  await expect(page.getByText('Locked')).toBeVisible()
  await expect(page.getByText('Leading')).toBeVisible()
})

test('nothing can be changed before logging in', async ({ page }) => {
  const { sent } = await open(page)
  await expect(page.getByRole('switch', { name: 'Oscillator' })).toBeDisabled()
  await expect(page.getByRole('button', { name: 'Restart audio' })).toBeDisabled()
  expect(sent).toEqual([])
})

test('log in and log out', async ({ page }) => {
  const { sent } = await open(page)
  await page.getByRole('button', { name: 'Log in' }).click()
  await page.getByLabel('Password').fill('wrong one')
  await page.getByRole('dialog').getByRole('button', { name: 'Log in' }).click()
  await expect(page.getByText('Wrong password.')).toBeVisible()
  await page.getByLabel('Password').fill('correct horse')
  await page.getByRole('dialog').getByRole('button', { name: 'Log in' }).click()
  await expect(page.getByRole('dialog')).toBeHidden()

  const tone = page.getByRole('switch', { name: 'Oscillator' })
  await expect(tone).toBeEnabled()
  await page.getByRole('button', { name: 'Log out' }).click()
  await expect(tone).toBeDisabled()
  expect(sent).toEqual([])
})

test('an open field is not disturbed by updates', async ({ page }) => {
  await open(page, (s) => (s.auth.logged_in = true))
  const field = page.getByLabel('Inputs', { exact: true })
  const handle = await field.elementHandle()
  await field.focus()
  await page.waitForTimeout(1500)
  expect(await handle!.evaluate((e) => e.isConnected && e === document.activeElement)).toBe(true)
})

test('the oscillator switches at once, without asking or restarting', async ({ page }) => {
  const { sent } = await open(page, (s) => (s.auth.logged_in = true))
  const tone = page.getByRole('switch', { name: 'Oscillator' })
  await expect(tone).toHaveAttribute('aria-checked', 'false')
  await expect(page.getByText('1,000 Hz on the outputs in red')).toBeVisible()
  await tone.click()
  // Before any answer from the device.
  await expect(tone).toHaveAttribute('aria-checked', 'true', { timeout: 100 })
  await expect(page.getByRole('dialog')).toBeHidden()
  await expect(tone).toContainText('On')
  await tone.click()
  await expect(tone).toHaveAttribute('aria-checked', 'false', { timeout: 100 })
  await expect.poll(() => sent).toEqual([
    { cmd: 'set_tone', on: true, channels: [1, 2], dbfs: -9 },
    { cmd: 'set_tone', on: false, channels: [1, 2], dbfs: -9 },
  ])
  // Still off after the next updates.
  await page.waitForTimeout(800)
  await expect(tone).toHaveAttribute('aria-checked', 'false')
})

test('a refused oscillator goes back and says why', async ({ page }) => {
  await open(page, (s) => (s.auth.logged_in = true))
  await page.route('**/api/control', (r) => r.fulfill({ status: 503, json: { error: 'audio is restarting' } }))
  const tone = page.getByRole('switch', { name: 'Oscillator' })
  await tone.click()
  await expect(page.getByRole('alert').filter({ hasText: 'audio is restarting' })).toBeVisible()
  await expect(tone).toHaveAttribute('aria-checked', 'false')
})

test('the oscillator goes to all outputs or just one', async ({ page }) => {
  const { sent } = await open(page, (s) => (s.auth.logged_in = true))
  const all = page.getByRole('button', { name: 'All', exact: true })
  const out1 = page.getByRole('button', { name: 'Output TX 1' })
  const out2 = page.getByRole('button', { name: 'Output TX 2' })
  await expect(all).toHaveAttribute('aria-pressed', 'true')
  await expect(page.getByText('Tone on: all')).toBeVisible()
  await page.getByRole('switch', { name: 'Oscillator' }).click()
  // From All, a click keeps only that output.
  await out2.click()
  await expect(out2).toHaveAttribute('aria-pressed', 'true', { timeout: 100 })
  await expect(out1).toHaveAttribute('aria-pressed', 'false')
  await expect(all).toHaveAttribute('aria-pressed', 'false')
  await expect(page.getByText('Tone on: TX 2')).toBeVisible()
  // Clicking it again keeps it; another one takes its place.
  await out2.click()
  await expect(out2).toHaveAttribute('aria-pressed', 'true')
  await out1.click()
  await expect(out1).toHaveAttribute('aria-pressed', 'true', { timeout: 100 })
  await expect(out2).toHaveAttribute('aria-pressed', 'false')
  await expect(all).toHaveAttribute('aria-pressed', 'false')
  await all.click()
  await expect(all).toHaveAttribute('aria-pressed', 'true', { timeout: 100 })
  await expect.poll(() => sent).toEqual([
    { cmd: 'set_tone', on: true, channels: [1, 2], dbfs: -9 },
    { cmd: 'set_tone', on: true, channels: [2], dbfs: -9 },
    { cmd: 'set_tone', on: true, channels: [2], dbfs: -9 },
    { cmd: 'set_tone', on: true, channels: [1], dbfs: -9 },
    { cmd: 'set_tone', on: true, channels: [1, 2], dbfs: -9 },
  ])
})

test('with All, the outputs are shown softly; one chosen alone is solid', async ({ page }) => {
  await open(page, (s) => (s.auth.logged_in = true))
  const all = page.getByRole('button', { name: 'All', exact: true })
  const out2 = page.getByRole('button', { name: 'Output TX 2' })
  const fill = (b: typeof all) => b.evaluate((e) => getComputedStyle(e).backgroundColor)
  await expect(out2).toHaveAttribute('aria-pressed', 'true')
  const solid = await fill(all)
  expect(await fill(out2)).not.toBe(solid)
  await out2.click()
  await page.mouse.move(0, 0)
  await expect.poll(() => fill(out2)).toBe(solid)
})

test('the oscillator level is typed, between -60 and 0 dBFS', async ({ page }) => {
  const { sent } = await open(page, (s) => (s.auth.logged_in = true))
  const level = page.getByRole('spinbutton', { name: 'Oscillator level' })
  await expect(level).toHaveValue('-9')
  await level.fill('-6')
  await level.press('Enter')
  await expect.poll(() => sent.map((s) => s.dbfs)).toEqual([-6])
  // Outside the range it is brought back; empty keeps the level.
  await level.fill('12')
  await level.press('Enter')
  await expect(level).toHaveValue('0')
  await level.fill('-200')
  await level.press('Enter')
  await expect(level).toHaveValue('-60')
  await level.fill('')
  await level.blur()
  await expect(level).toHaveValue('-60')
  await expect.poll(() => sent.map((s) => s.dbfs)).toEqual([-6, 0, -60])
})

test('typing boxes have no focus outline; buttons keep it', async ({ page }) => {
  await open(page, (s) => (s.auth.logged_in = true))
  const outline = () => page.evaluate(() => getComputedStyle(document.activeElement!).outlineStyle)
  for (const name of ['Oscillator level', 'Inputs']) {
    await page.getByRole('spinbutton', { name, exact: true }).focus()
    expect(await outline()).toBe('none')
  }
  await page.keyboard.press('Shift+Tab')
  await page.getByRole('switch', { name: 'Oscillator' }).focus()
  expect(await outline()).toBe('solid')
})

test('in charts with several lines, each value is under its label', async ({ page }) => {
  await open(page, () => {}, '#monitor')
  const cpu = page.getByRole('figure', { name: 'Processor' })
  const label = (await cpu.getByText('Core 1', { exact: true }).boundingBox())!
  const value = (await cpu.getByText('20 %', { exact: true }).boundingBox())!
  expect(value.y).toBeGreaterThanOrEqual(label.y + label.height - 1)
  // All plots start at the same height, with one line or several.
  const top = async (name: string) => {
    const f = (await page.getByRole('figure', { name }).boundingBox())!
    return (await page.getByRole('figure', { name }).locator('canvas').boundingBox())!.y - f.y
  }
  expect(await top('Processor')).toBe(await top('Temperature'))
})

test('every core is drawn when the page opens on Monitoring', async ({ page }) => {
  await open(page, () => {}, '#monitor')
  const canvas = page.getByRole('figure', { name: 'Processor' }).locator('canvas')
  // Pixels of the second line's colour (#0d9488).
  const drawn = () =>
    canvas.evaluate((c: HTMLCanvasElement) => {
      const d = c.getContext('2d')!.getImageData(0, 0, c.width, c.height).data
      let n = 0
      for (let i = 0; i < d.length; i += 4) if (d[i + 3] > 200 && Math.abs(d[i] - 13) < 12 && Math.abs(d[i + 1] - 148) < 12 && Math.abs(d[i + 2] - 136) < 12) n++
      return n
    })
  await expect.poll(drawn).toBeGreaterThan(100)
})

test('logs: newest first, filtered by level, service and text', async ({ page }) => {
  await open(page, () => {}, '#monitor')
  const logs = page.getByRole('region', { name: 'Logs' })
  const rows = logs.getByRole('row')
  await expect(rows).toHaveCount(4)
  await expect(rows.nth(1)).toContainText('tx lag of 635 samples detected')
  await expect(rows.nth(1)).toContainText('inferno_aoip::flows_tx')
  await expect(rows.nth(3)).toContainText('giving the clock')
  await logs.getByLabel('Level').selectOption('warn')
  await expect(rows).toHaveCount(3)
  await logs.getByLabel('Level').selectOption('error')
  await expect(rows).toHaveCount(2)
  await logs.getByLabel('Level').selectOption('all')
  await logs.getByLabel('Service').selectOption('clock')
  await expect(rows).toHaveCount(2)
  await logs.getByLabel('Service').selectOption('all')
  await logs.getByLabel('Search').fill('HOST stopped')
  await expect(rows).toHaveCount(2)
  await expect(logs.getByText('1 of 3 lines')).toBeVisible()
  await logs.getByLabel('Search').fill('nothing like this')
  await expect(logs.getByText('No lines in this range.')).toBeVisible()
})

test('logs say why they are missing', async ({ page }) => {
  await open(page, () => {}, '#monitor')
  await page.route('**/api/logs*', (r) => r.fulfill({ status: 503, json: { error: 'No journal files were found.' } }))
  await page.reload()
  await expect(page.getByRole('alert').filter({ hasText: 'The logs cannot be read: No journal files were found.' })).toBeVisible()
})

test('switching to Monitoring moves nothing', async ({ page }) => {
  await open(page)
  await page.getByRole('heading', { name: 'Oscillator' }).waitFor()
  // Click and then watch every frame: where the charts end and how tall the first one is.
  const watch = () =>
    page.evaluate(async () => {
      const seen = new Set<string>()
      ;(document.querySelector('a[href="#monitor"]') as HTMLElement).click()
      const end = performance.now() + 1500
      while (performance.now() < end) {
        await new Promise(requestAnimationFrame)
        const fig = document.querySelector('figure')
        const device = [...document.querySelectorAll('h2')].find((h) => h.textContent === 'Device')
        seen.add(`${Math.round(fig?.getBoundingClientRect().height ?? -1)} ${Math.round(device?.getBoundingClientRect().top ?? -1)}`)
      }
      return [...seen]
    })
  expect(await watch()).toHaveLength(1)
  // Away and back: the charts are kept, not rebuilt.
  await page.getByRole('tab', { name: 'Audio' }).click()
  expect(await watch()).toHaveLength(1)
})

test('restarting asks first', async ({ page }) => {
  const { sent } = await open(page, (s) => (s.auth.logged_in = true))
  await page.getByRole('button', { name: 'Restart audio' }).click()
  const ask = page.getByRole('dialog', { name: 'Restart audio' })
  await expect(ask).toContainText('Restart the audio?')
  await ask.getByRole('button', { name: 'Restart audio' }).click()
  await expect.poll(() => sent).toEqual([{ cmd: 'restart' }])
  await expect(ask).toBeHidden()
})

test('changes the number of channels', async ({ page }) => {
  const { sent } = await open(page, (s) => (s.auth.logged_in = true))
  const rx = page.getByLabel('Inputs', { exact: true })
  const tx = page.getByLabel('Outputs', { exact: true })
  const apply = page.getByRole('button', { name: 'Apply' })
  await expect(rx).toHaveValue('2')
  await expect(apply).toBeDisabled()
  await rx.fill('65')
  await expect(apply).toBeDisabled()
  await rx.fill('64')
  await tx.fill('0')
  await apply.click()
  await page.getByRole('dialog', { name: 'Apply' }).getByRole('button', { name: 'Apply' }).click()
  await expect.poll(() => sent).toEqual([{ cmd: 'set_channels', rx: 64, tx: 0 }])
})

test('channel counts can be typed and erased with the keyboard', async ({ page }) => {
  await open(page, (s) => (s.auth.logged_in = true))
  const rx = page.getByLabel('Inputs', { exact: true })
  await rx.click()
  await rx.press('End')
  await rx.press('Backspace')
  await expect(rx).toHaveValue('')
  // The page refreshes every 300 ms; the field must keep what the user typed.
  await page.waitForTimeout(700)
  await expect(rx).toHaveValue('')
  await rx.pressSequentially('16')
  await page.waitForTimeout(700)
  await expect(rx).toHaveValue('16')
  await expect(page.getByRole('button', { name: 'Apply' })).toBeEnabled()
})

test('the USB sound card takes 64 channels each way too', async ({ page }) => {
  await open(page, (s) => {
    s.auth.logged_in = true
    s.audio.usb = { capture: { open: true, active: true, drift_ppm: 0, resyncs: 0, xruns: 0 }, playback: { open: true, active: true, drift_ppm: 0, resyncs: 0, xruns: 0 } }
  })
  const rx = page.getByLabel('Inputs', { exact: true })
  const apply = page.getByRole('button', { name: 'Apply' })
  await rx.fill('64')
  await expect(apply).toBeEnabled()
  await rx.fill('65')
  await expect(apply).toBeDisabled()
  // One limit for both, so the hint does not repeat it for the USB sound card.
  await expect(page.getByText('Up to 64 each way. Applying restarts the audio.')).toBeVisible()
})

test('a lower USB limit is still told apart', async ({ page }) => {
  await open(page, (s) => {
    s.auth.logged_in = true
    s.audio.max_usb_channels = 27
    s.audio.usb = { capture: { open: true, active: true, drift_ppm: 0, resyncs: 0, xruns: 0 }, playback: { open: true, active: true, drift_ppm: 0, resyncs: 0, xruns: 0 } }
  })
  await page.getByLabel('Inputs', { exact: true }).fill('28')
  await expect(page.getByRole('button', { name: 'Apply' })).toBeDisabled()
  await expect(page.getByText('Up to 64 each way (27 with the USB sound card). Applying restarts the audio.')).toBeVisible()
})

test('problems are visible', async ({ page }) => {
  await open(page, (s) => {
    s.audio = null
    s.clock = null
    s.auth.password_set = false
    s.system.throttled.undervoltage = true
  })
  await expect(page.getByText('The audio service is not running.')).toBeVisible()
  await page.getByRole('tab', { name: 'Monitoring' }).click()
  await expect(page.getByText('The clock service is not running.')).toBeVisible()
  await expect(page.getByRole('alert').filter({ hasText: 'Low supply voltage' })).toBeVisible()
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
    s.audio.usb = {
      capture: { open: true, active: true, drift_ppm: -12.34, resyncs: 1, xruns: 7 },
      playback: { open: false, active: false, drift_ppm: 0, resyncs: 0, xruns: 0 },
    }
  })
  await expect(page.getByText('-12.3 ppm')).toBeVisible()
  await expect(page.getByText('Not available')).toBeVisible()
  await expect(page.getByRole('row', { name: /Dropouts/ })).toHaveText(/Dropouts\s*7\s*0/)
})

for (const [width, name] of [[360, 'phone'], [1280, 'desktop']] as const) {
  test(`fits a ${name} screen`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 })
    await open(page, (s) => (s.auth.logged_in = true))
    expect(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth)).toBeLessThanOrEqual(0)
    await page.screenshot({ path: `test-results/${name}.png`, fullPage: true })
    await page.getByRole('tab', { name: 'Monitoring' }).click()
    await expect(page.getByRole('figure').first().locator('canvas')).toBeVisible()
    expect(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth)).toBeLessThanOrEqual(0)
    await page.screenshot({ path: `test-results/${name}-monitor.png`, fullPage: true })
  })
}

test.describe('Spanish', () => {
  test.use({ locale: 'es-ES' })
  test('follows the browser language', async ({ page }) => {
    await open(page)
    await expect(page.getByRole('heading', { name: 'Oscilador' })).toBeVisible()
    await page.getByRole('tab', { name: 'Monitorización' }).click()
    await expect(page.getByText('39,5 °C')).toBeVisible()
  })
})

test('the history is asked for every two seconds, not nonstop', async ({ page }) => {
  let calls = 0
  page.on('request', (r) => r.url().includes('/api/history') && calls++)
  await open(page)
  await page.waitForTimeout(5000)
  expect(calls).toBeLessThan(6)
})

test('a level below the meter floor does not break the page', async ({ page }) => {
  // A WING sends -100 dBFS of noise on its unused inputs.
  const errors: string[] = []
  page.on('pageerror', (e) => errors.push(e.message))
  await open(page, (s) => {
    s.audio.rx[0].peak_db = -100
    s.audio.tx[0].peak_db = -138.5
  })
  await expect(page.getByRole('spinbutton', { name: 'Inputs' })).toHaveValue('2')
  await expect(page.getByRole('spinbutton', { name: 'Outputs' })).toHaveValue('2')
  await page.getByRole('tab', { name: 'Meters' }).click()
  await expect(page.getByRole('heading', { name: 'Inputs' })).toBeVisible()
  expect(errors).toEqual([])
})
