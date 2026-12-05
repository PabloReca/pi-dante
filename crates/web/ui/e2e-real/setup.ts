// Two devices with a simulated clock: B sends its oscillator to A; A's web listens on
// 127.0.0.1:8811.
import { execFileSync, spawn, type ChildProcess } from 'node:child_process'
import { mkdirSync, mkdtempSync, openSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'

export default async function setup() {
  const bin = process.env.PI_DANTE_BIN
  if (!bin) throw new Error('set PI_DANTE_BIN to the folder with the pi-dante binary')
  const iface = process.env.IFACE ?? 'eth0'
  const d = mkdtempSync(join(tmpdir(), 'pdreal-'))
  const env = { ...process.env, HOME: d }
  const procs: ChildProcess[] = []
  const start = (name: string, ...args: string[]) => {
    const log = openSync(join(d, `${name}.log`), 'a')
    procs.push(spawn(join(bin, 'pi-dante'), args, { env, cwd: d, stdio: ['ignore', log, log] }))
  }
  for (const [n, other, tone, pid, port] of [
    ['a', 'b', 'false', 101, 14400],
    ['b', 'a', 'true', 102, 14500],
  ] as const) {
    mkdirSync(join(d, `state-${n}`))
    const subs = [1, 2].map((i) => `[[subscriptions]]\nrx = ${i}\nchannel = "0${i}"\ndevice = "pdtest-${other}"\n`).join('')
    writeFileSync(
      join(d, `${n}.toml`),
      `name = "pdtest-${n}"\ninterface = "${iface}"\ndevice = ""\ntone = ${tone}\ntone_hz = 997.0\n` +
        `clock_path = "${d}/clock"\ncontrol_socket = "${d}/${n}.sock"\nmonitor_socket = "${d}/${n}-monitor.sock"\n` +
        `state_dir = "${d}/state-${n}"\ninferno = { PROCESS_ID = "${pid}", ALT_PORT = "${port}" }\n${subs}`,
    )
  }
  execFileSync(join(bin, 'pi-dante'), ['set-password', '--file', join(d, 'pw')], { input: 'correct horse\n', env })
  start('clock', 'lab-clock', '--socket', join(d, 'clock'))
  await new Promise((r) => setTimeout(r, 1000))
  start('a', 'audio', '--config', join(d, 'a.toml'))
  start('b', 'audio', '--config', join(d, 'b.toml'))
  start('web', 'web', '--listen', '127.0.0.1:8811', '--audio-socket', join(d, 'a.sock'), '--clock-socket', join(d, 'none.sock'),
    '--monitor-socket', join(d, 'a-monitor.sock'), '--password-file', join(d, 'pw'))
  const end = Date.now() + 40_000
  for (;;) {
    try {
      const s = await (await fetch('http://127.0.0.1:8811/api/state')).json()
      if (s.audio?.rx.every((c: { peak_db: number | null }) => c.peak_db !== null && Math.abs(c.peak_db + 9) < 0.5)) break
    } catch {}
    if (Date.now() > end) throw new Error(`the devices did not start; logs in ${d}`)
    await new Promise((r) => setTimeout(r, 500))
  }
  return async () => procs.forEach((p) => p.kill())
}
