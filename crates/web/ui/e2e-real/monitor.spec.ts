import { expect, test, type Page } from '@playwright/test'
import { LEVEL, record, recorded } from '../e2e/audio'

// The main audio is checked by tools/e2e/monitor_loop.py, without a browser: Chromium in the same
// machine as the simulated devices disturbs their audio even while it only shows the page (measured
// 2026-12-05: 8 glitches in 20 s with the browser idle, 0 without it). On a Pi the browser is on
// another computer.

const card = (page: Page) => page.getByRole('region', { name: 'Monitor' })

async function logIn(page: Page) {
  await page.goto('/#tools')
  await page.getByRole('button', { name: 'Log in' }).click()
  await page.getByLabel('Password').fill('correct horse')
  await page.getByRole('dialog').getByRole('button', { name: 'Log in' }).click()
  await expect(page.getByRole('button', { name: 'Log out' })).toBeVisible()
}

test('plain HTTP: no secure context, no AudioWorklet, and it still plays', async ({ page }) => {
  await record(page)
  await logIn(page)
  expect(await page.evaluate(() => [isSecureContext, typeof new AudioContext().audioWorklet])).toEqual([false, 'undefined'])
  await card(page).getByRole('button', { name: 'Monitor' }).click()
  await expect(card(page).getByRole('status')).toContainText(/Latency \d+ ms/)
  await expect(card(page).getByRole('status')).not.toContainText('Checking the network')
  // Exact audio, unless the card reported lost blocks or dropouts while it played (Chromium in
  // the same machine as the devices can starve them).
  let reported = false
  let status = ''
  for (let i = 0; i < 10; i++) {
    await page.waitForTimeout(1000)
    status = (await card(page).getByRole('status').textContent()) ?? ''
    console.log(status)
    reported ||= !status.includes(' 0 blocks lost, 0 dropouts')
  }
  expect(Number(status.match(/Latency (\d+)/)![1])).toBeLessThan(150)
  await card(page).getByRole('button', { name: 'Stop' }).click()
  const r = await recorded(page)
  console.log(JSON.stringify(r))
  expect(r.L.seconds).toBeGreaterThan(8)
  expect(Math.abs(r.L.peak - LEVEL)).toBeLessThan(0.001)
  if (!reported) {
    // Chromium in a busy virtual machine skips 128-frame render quanta even with its own
    // oscillator (measured 2026-12-05: 0, 2 and 1 skips in three 11 s runs, always a multiple of 128
    // frames apart). Those are tolerated; pi-dante's blocks are 480 frames, so a glitch of its own
    // would not fall on that grid (except by a 1 in 128 chance).
    const events = r.L.all.filter((v, i, a) => i === 0 || v - a[i - 1] > 3)
    console.log('glitch events', events, events.map((v) => (v - events[0]) % 128))
    expect(events.every((v) => (v - events[0]) % 128 === 0)).toBe(true)
  }
})

test('another browser takes control at once', async ({ page, browser }) => {
  await logIn(page)
  await card(page).getByRole('button', { name: 'Monitor' }).click()
  await expect(card(page).getByRole('status')).toContainText(/Latency \d+ ms/)
  const other = await (await browser.newContext()).newPage()
  await logIn(other)
  await expect(card(other).getByText(/^In use by Chrome · Linux \(127\.0\.0\.1\) since \d\d:\d\d( [AP]M)?\.$/)).toBeVisible()
  await card(other).getByRole('button', { name: 'Take control' }).click()
  await expect(card(other).getByRole('status')).toContainText(/Latency \d+ ms/)
  await expect(card(page).getByText(/^Chrome · Linux \(127\.0\.0\.1\) took control at \d\d:\d\d( [AP]M)?\.$/)).toBeVisible()
  await page.waitForTimeout(2000)
  await expect(card(page).getByRole('button', { name: 'Stop' })).toHaveCount(0)
  await expect(card(other).getByRole('button', { name: 'Stop' })).toBeVisible()
})
