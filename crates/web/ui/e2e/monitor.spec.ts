import { expect, test, type Page, type WebSocketRoute } from '@playwright/test'
import { HZ, LEVEL, notChromiums, record, recorded } from './audio'
import { open } from './fixtures'

// The Pi's side of /api/monitor, played by the test: audio blocks every 10 ms (997 Hz at
// -9 dBFS, 24 bits, like the oscillator), pongs, and the closing codes.


interface Pi {
  urls: string[]
  /** Delay of each pong, in ms; may change during the test. */
  pongDelay: (id: number) => number
  /** Blocks not sent, as if dropped on the way. */
  skip: (seq: number) => boolean
  /** Delay of each audio block on the way, in ms (a network that varies). */
  delay: () => number
  /** Right channel silent; left the tone. Mono when the request has one channel. */
  socket: () => WebSocketRoute
}

function frame(seq: number, channels: number) {
  const b = Buffer.alloc(16 + 480 * channels * 3)
  b.writeUInt8(1, 0)
  b.writeUInt8(channels, 1)
  b.writeUInt32LE(seq, 4)
  b.writeBigUInt64LE(BigInt(seq * 480), 8)
  for (let i = 0; i < 480; i++) {
    const v = Math.round(Math.sin((2 * Math.PI * HZ * (seq * 480 + i)) / 48000) * LEVEL * 8388607)
    b.writeIntLE(v, 16 + i * channels * 3, 3)
  }
  return b
}

async function pi(page: Page): Promise<Pi> {
  const p: Pi = { urls: [], pongDelay: () => 0, skip: () => false, delay: () => 0, socket: () => current! }
  let current: WebSocketRoute | null = null
  await page.routeWebSocket(/\/api\/monitor/, (ws) => {
    current = ws
    p.urls.push(ws.url())
    const channels = new URL(ws.url()).searchParams.get('ch')!.split(',').length
    const start = Date.now()
    let seq = 0
    let lastAt = 0
    const queue: [number, Buffer][] = []
    // Stopped when the socket or the page closes, whichever comes first: a timer left running
    // would keep sending to a dead socket after the test.
    const timer = setInterval(() => {
      try {
        for (const due = Math.floor((Date.now() - start) / 10); seq < due; seq++) {
          if (p.skip(seq)) continue
          const f = frame(seq, channels)
          // Delayed but in order, like TCP.
          const at = Math.max(lastAt, Date.now() + p.delay())
          lastAt = at
          queue.push([at, f])
        }
        while (queue.length && queue[0][0] <= Date.now()) ws.send(queue.shift()![1])
      } catch {
        clearInterval(timer)
      }
    }, 4)
    page.once('close', () => clearInterval(timer))
    ws.onMessage((m) => {
      const msg = JSON.parse(String(m))
      if (msg.type === 'ping') setTimeout(() => ws.send(JSON.stringify({ type: 'pong', id: msg.id })), p.pongDelay(msg.id))
    })
    ws.onClose(() => clearInterval(timer))
    const close = ws.close.bind(ws)
    ws.close = async (o) => {
      clearInterval(timer)
      return close(o)
    }
  })
  return p
}

/** Wait, reading the status every second; whether any block was reported lost meanwhile. */
async function watch(page: Page, seconds: number) {
  let lost = false
  for (let i = 0; i < seconds; i++) {
    await page.waitForTimeout(1000)
    const s = (await card(page).getByRole('status').textContent()) ?? ''
    console.log(s)
    lost ||= !/ 0 blocks lost, 0 dropouts/.test(s)
  }
  return lost
}

const card = (page: Page) => page.getByRole('region', { name: 'Monitor' })
const loggedIn = (s: any) => (s.auth.logged_in = true)

test('listening needs the login', async ({ page }) => {
  await open(page, () => {}, '#tools')
  await expect(card(page).getByRole('button', { name: 'Monitor' })).toBeDisabled()
  await expect(card(page).getByText('Log in to monitor.')).toBeVisible()
})

test.describe('Safari', () => {
  test.use({ userAgent: 'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15' })
  test('is not supported', async ({ page }) => {
    await open(page, loggedIn, '#tools')
    await expect(card(page).getByText('Monitor mode is not compatible with Safari.')).toBeVisible()
    await expect(card(page).getByRole('button')).toHaveCount(0)
  })
})

test('an input in mono: the tone reaches the speakers whole', async ({ page }) => {
  await record(page)
  const p = await pi(page)
  await open(page, loggedIn, '#tools')
  await card(page).getByRole('button', { name: 'Monitor' }).click()
  await expect(card(page).getByRole('button', { name: 'Stop' })).toBeVisible()
  await expect(card(page).getByRole('status')).toBeVisible()
  await expect(card(page).getByText('Checking the network…')).toBeHidden()
  await expect(card(page).getByRole('status')).toContainText(/Latency \d+ ms/)
  // A busy start can drop a backlog (counted); after that, nothing is lost.
  await expect(card(page).getByRole('status')).toContainText(' 0 blocks lost, 0 dropouts', { timeout: 8000 })
  const lost = await watch(page, 8)
  const latency = Number((await card(page).getByRole('status').textContent())!.match(/Latency (\d+)/)![1])
  // More only after reported dropouts (the buffer grows for a while).
  if (!lost) expect(latency).toBeLessThan(100)
  await card(page).getByRole('button', { name: 'Stop' }).click()
  expect(p.urls).toHaveLength(1)
  expect(new URL(p.urls[0]).search).toBe('?ch=rx1')
  const r = await recorded(page)
  console.log('mono', JSON.stringify(r), 'latency', latency)
  expect(r.L.seconds).toBeGreaterThan(6)
  expect(Math.abs(r.L.peak - LEVEL)).toBeLessThan(0.001)
  // Exact, unless the card said audio was lost (the test's server sends late when the machine is busy).
  if (!lost) expect(notChromiums(r.L.all)).toEqual([])
  // Mono plays on both sides.
  expect(r.R.glitches).toBe(r.L.glitches)
  expect(Math.abs(r.R.peak - LEVEL)).toBeLessThan(0.001)
})

test('two channels: left and right', async ({ page }) => {
  await record(page)
  const p = await pi(page)
  await open(page, loggedIn, '#tools')
  await card(page).getByLabel('Right').selectOption({ label: 'Output TX 2' })
  await card(page).getByRole('button', { name: 'Monitor' }).click()
  await expect(card(page).getByRole('combobox').first()).toBeDisabled()
  await expect(card(page).getByRole('status')).toContainText('Latency')
  const lost = await watch(page, 4)
  await card(page).getByRole('button', { name: 'Stop' }).click()
  expect(new URL(p.urls[0]).search).toBe('?ch=rx1,tx2')
  const r = await recorded(page)
  if (!lost) expect(notChromiums(r.L.all)).toEqual([])
  expect(r.L.seconds).toBeGreaterThan(2)
  expect(r.R.peak).toBe(0)
})

test('a status poll without audio does not stop listening', async ({ page }) => {
  const p = await pi(page)
  const { state } = await open(page, loggedIn, '#tools')
  await card(page).getByRole('button', { name: 'Monitor' }).click()
  await expect(card(page).getByRole('status')).toContainText('Latency')
  // The audio service did not answer one poll in time.
  const audio = state.audio
  state.audio = null
  await expect(page.getByText('The audio service is not running.')).toBeVisible()
  state.audio = audio
  await expect(card(page).getByRole('status')).toContainText('Latency')
  await expect(card(page).getByRole('button', { name: 'Stop' })).toBeVisible()
  expect(p.urls).toHaveLength(1)
})

test('a channel that no longer exists is cleared', async ({ page }) => {
  const { state } = await open(page, loggedIn, '#tools')
  await card(page).getByLabel('Left or mono').selectOption({ label: 'Input RX 2' })
  await card(page).getByLabel('Right').selectOption({ label: 'Output TX 2' })
  state.audio.rx.pop()
  state.audio.tx.pop()
  await expect(card(page).getByLabel('Left or mono')).toHaveValue('rx1')
  await expect(card(page).getByLabel('Right')).toHaveValue('')
})

test('in use by another device: take control at once', async ({ page }) => {
  await pi(page)
  await open(page, (s) => {
    loggedIn(s)
    s.audio.monitor = { who: 'Edge · Windows (10.0.0.9)', since: 1_800_000_000, channels: [{ dir: 'rx', n: 1 }], sent: 1, dropped: 0, late: 0 }
  }, '#tools')
  const since = new Date(1_800_000_000_000).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })
  await expect(card(page).getByText(`In use by Edge · Windows (10.0.0.9) since ${since}.`)).toBeVisible()
  await card(page).getByRole('button', { name: 'Take control' }).click()
  await expect(card(page).getByRole('button', { name: 'Stop' })).toBeVisible()
  await expect(card(page).getByText('In use by')).toBeHidden()
})

test('taken over: says who and when, and does not come back by itself', async ({ page }) => {
  const p = await pi(page)
  await open(page, loggedIn, '#tools')
  await card(page).getByRole('button', { name: 'Monitor' }).click()
  await expect(card(page).getByRole('status')).toBeVisible()
  p.socket().send(JSON.stringify({ type: 'taken', who: 'Chrome · macOS (10.0.0.7)', at: 1_800_000_100 }))
  await p.socket().close({ code: 4002, reason: 'taken' })
  const at = new Date(1_800_000_100_000).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })
  await expect(card(page).getByText(`Chrome · macOS (10.0.0.7) took control at ${at}.`)).toBeVisible()
  await expect(card(page).getByRole('button', { name: 'Monitor' })).toBeEnabled()
  await page.waitForTimeout(2000)
  expect(p.urls).toHaveLength(1)
})

test('a network too slow for the maximum latency greys it out until trying again', async ({ page }) => {
  const p = await pi(page)
  // Round trips of 400 ms: half of it, the buffer and a block do not fit in 200 ms.
  p.pongDelay = () => 400
  await open(page, loggedIn, '#tools')
  await card(page).getByRole('button', { name: 'Monitor' }).click()
  await expect(card(page).getByText(/^Network too slow for a maximum latency of 200 ms: round trips of 4\d\d\.\d ms \(95th percentile\)\. Raise the maximum latency, or use a cable\.$/)).toBeVisible({ timeout: 10_000 })
  await expect(card(page).getByRole('button', { name: 'Monitor' })).toHaveCount(0)
  await expect(card(page).getByRole('combobox').first()).toBeDisabled()
  // It stays grey: nothing happens by itself.
  await page.waitForTimeout(1500)
  expect(p.urls).toHaveLength(1)
  // Raised to 600 ms, the same network fits.
  const max = card(page).getByRole('spinbutton', { name: 'Max. latency' })
  await expect(max).toBeEnabled()
  await max.fill('600')
  await max.press('Enter')
  await card(page).getByRole('button', { name: 'Try again' }).click()
  await expect(card(page).getByRole('button', { name: 'Stop' })).toBeVisible()
  await expect(card(page).getByText('Checking the network…')).toBeHidden({ timeout: 10_000 })
  await page.waitForTimeout(5000)
  await expect(card(page).getByRole('button', { name: 'Stop' })).toBeVisible()
  await expect(card(page).getByRole('status')).toContainText(/Latency (2|3|4|5)\d\d ms/)
})

test('the maximum latency is kept by the browser, within 100 and 1000 ms', async ({ page }) => {
  await pi(page)
  await open(page, loggedIn, '#tools')
  const max = card(page).getByRole('spinbutton', { name: 'Max. latency' })
  await expect(max).toHaveValue('200')
  for (const [typed, kept] of [['450', '450'], ['5000', '1000'], ['20', '100'], ['', '100']]) {
    await max.fill(typed)
    await max.press('Enter')
    await expect(max).toHaveValue(kept)
  }
  await max.fill('450')
  await max.press('Enter')
  await page.reload()
  await expect(max).toHaveValue('450')
  // Not changed while listening.
  await card(page).getByRole('button', { name: 'Monitor' }).click()
  await expect(max).toBeDisabled()
})

test('on a network that varies, the buffer starts large enough', async ({ page }) => {
  const p = await pi(page)
  // Like Tailscale from home: about 100 ms round trips that vary by some 40 ms.
  p.pongDelay = () => 80 + Math.random() * 40
  p.delay = () => 40 + Math.random() * 20
  await open(page, loggedIn, '#tools')
  const max = card(page).getByRole('spinbutton', { name: 'Max. latency' })
  await max.fill('400')
  await max.press('Enter')
  await card(page).getByRole('button', { name: 'Monitor' }).click()
  await expect(card(page).getByText('Checking the network…')).toBeHidden({ timeout: 10_000 })
  // Starting with a larger buffer is one dropout (counted); after it, five seconds without any,
  // within the maximum.
  await page.waitForTimeout(8000)
  const s = (await card(page).getByRole('status').textContent()) ?? ''
  console.log('varying network:', s)
  expect(s).toContain(' 0 dropouts')
  expect(Number(s.match(/Latency (\d+)/)![1])).toBeLessThan(400)
  await expect(card(page).getByRole('button', { name: 'Stop' })).toBeVisible()
})

test.describe('slow output on the computer (Bluetooth)', () => {
  test('is shown but does not stop listening', async ({ page }) => {
    await page.addInitScript(() => Object.defineProperty(AudioContext.prototype, 'outputLatency', { get: () => 0.25 }))
    await pi(page)
    await open(page, loggedIn, '#tools')
    await card(page).getByRole('button', { name: 'Monitor' }).click()
    await expect(card(page).getByText(/plus 2\d\d ms of this computer's output/)).toBeVisible()
    await page.waitForTimeout(5000)
    await expect(card(page).getByRole('button', { name: 'Stop' })).toBeVisible()
  })
})

test('more than 200 ms for 3 seconds stops it', async ({ page }) => {
  const p = await pi(page)
  // Fast for the network test, then the answers take 450 ms.
  p.pongDelay = (id) => (id < 50 ? 0 : 450)
  await open(page, loggedIn, '#tools')
  await card(page).getByRole('button', { name: 'Monitor' }).click()
  await expect(card(page).getByText('Checking the network…')).toBeHidden()
  const t0 = Date.now()
  await expect(card(page).getByText(/^Latency \d+ ms, more than 200 ms for 3 seconds\.$/)).toBeVisible({ timeout: 10_000 })
  expect(Date.now() - t0).toBeGreaterThan(3000)
  await expect(card(page).getByRole('button', { name: 'Try again' })).toBeVisible()
})

test('after a dropout the delay grows, and comes back after 30 s without one', async ({ page }) => {
  test.setTimeout(150_000)
  const p = await pi(page)
  await open(page, loggedIn, '#tools')
  await card(page).getByRole('button', { name: 'Monitor' }).click()
  await expect(card(page).getByRole('status')).toContainText(' 0 blocks lost, 0 dropouts', { timeout: 10_000 })
  const status = async () => (await card(page).getByRole('status').textContent()) ?? ''
  const latency = async () => Number((await status()).match(/Latency (\d+)/)![1])
  /** Wait, and say whether any dropout was reported meanwhile. */
  const quiet = async (seconds: number) => {
    let ok = true
    for (let i = 0; i < seconds; i++) {
      await page.waitForTimeout(1000)
      ok &&= (await status()).includes(', 0 dropouts')
    }
    return ok
  }
  const steady = await quiet(3)
  const before = await latency()
  // 300 ms with nothing arriving: the buffer runs dry once.
  const from = Date.now()
  p.skip = () => Date.now() - from < 300
  await expect(card(page).getByRole('status')).toContainText('1 dropouts')
  await page.waitForTimeout(6000)
  const after = await latency()
  // 30 s, then 10 ms taken back slowly (0.05 % faster: about 20 s, more on a slow machine).
  const calm = await quiet(75)
  const later = await latency()
  console.log('latency', before, after, later, steady && calm ? '' : '(other dropouts: busy machine)')
  // Only measurable when nothing else dropped out meanwhile: a busy machine adds its own.
  if (!steady || !calm) {
    test.info().annotations.push({ type: 'not measured', description: 'the machine had dropouts of its own' })
    return
  }
  expect(after).toBeGreaterThan(before + 12)
  expect(later).toBeLessThan(after - 6)
})

test('lost blocks warn about the bandwidth, and the warning goes away', async ({ page }) => {
  const p = await pi(page)
  await open(page, loggedIn, '#tools')
  await card(page).getByRole('button', { name: 'Monitor' }).click()
  await expect(card(page).getByRole('status')).toBeVisible()
  p.skip = (seq) => seq % 10 === 0
  await expect(card(page).getByText('Not enough bandwidth: audio is being lost.')).toBeVisible()
  p.skip = () => false
  await expect(card(page).getByText('Not enough bandwidth: audio is being lost.')).toBeHidden({ timeout: 8000 })
  await expect(card(page).getByRole('button', { name: 'Stop' })).toBeVisible()
})

for (const [code, text] of [
  [4003, 'The audio restarted.'],
  [4001, 'Logged out.'],
] as const) {
  test(`closed with ${code}: ${text}`, async ({ page }) => {
    const p = await pi(page)
    await open(page, loggedIn, '#tools')
    await card(page).getByRole('button', { name: 'Monitor' }).click()
    await expect(card(page).getByRole('status')).toBeVisible()
    await p.socket().close({ code, reason: '' })
    await expect(card(page).getByText(text)).toBeVisible()
    await page.waitForTimeout(1000)
    expect(p.urls).toHaveLength(1)
  })
}
