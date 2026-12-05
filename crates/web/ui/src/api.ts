type SourceState = 'searching' | 'connecting' | 'receiving' | 'failed'

export interface Source {
  channel: string
  device: string
  state: SourceState
}
export interface Channel {
  name: string
  peak_db: number | null
  source?: Source
}
export interface Stream {
  open: boolean
  active: boolean
  drift_ppm: number
  resyncs: number
  xruns: number
}
export interface Audio {
  name: string
  max_channels: number
  max_usb_channels: number
  version: string
  /** Test tone on every output, instead of the computer's audio. */
  tone: { on: boolean; hz: number; dbfs: number; channels: number[] }
  sample_rate: number
  latency_ms: number
  clock_ready: boolean
  uptime_s: number
  rx: Channel[]
  tx: Channel[]
  usb: { capture: Stream; playback: Stream } | null
  devices: { name: string; channels: string[] }[]
  /** Who is listening from a browser; only shown when logged in. */
  monitor?: { who: string; since: number; channels: { dir: 'rx' | 'tx'; n: number }[]; sent: number; dropped: number; late: number }
}
interface Usage {
  used: number
  total: number
}
export interface System {
  model: string | null
  hostname: string | null
  kernel: string | null
  uptime_s: number | null
  load: number[] | null
  cores: number[]
  cpu_mhz: number | null
  memory: Usage | null
  disk: Usage | null
  temperature_c: number | null
  fan_rpm: number | null
  power_w: number | null
  throttled: {
    undervoltage: boolean
    frequency_capped: boolean
    throttled: boolean
    hot: boolean
    since_boot: boolean
  } | null
  network: {
    name: string
    up: boolean
    mbps: number | null
    address: string | null
    rx_bps: number
    tx_bps: number
    errors: number
  }[]
}
export interface Clock {
  port_state: string | null
  identity: number[] | string | null
  leader: number[] | string | null
  offset: number | null
  delay: number | null
}
export interface State {
  system: System
  audio: Audio | null
  clock: Clock | null
  auth: { password_set: boolean; logged_in: boolean }
  version: string
}

export class ApiError extends Error {
  constructor(
    public status: number,
    message: string,
  ) {
    super(message)
  }
}

async function request(path: string, body?: unknown) {
  if (import.meta.env.MODE === 'demo') {
    const { demo } = await import('./demo')
    try {
      return await demo(path, body)
    } catch (e: any) {
      throw new ApiError(e.status ?? 400, e.message)
    }
  }
  const r = await fetch(path, {
    method: body === undefined ? 'GET' : 'POST',
    headers: body === undefined ? {} : { 'content-type': 'application/json' },
    body: body === undefined ? undefined : JSON.stringify(body),
    signal: AbortSignal.timeout(8000),
  })
  const data = await r.json().catch(() => ({}))
  if (!r.ok) throw new ApiError(r.status, data.error ?? r.statusText)
  return data
}

/** The last hour, one point per second, as columns. */
export interface History {
  t: number[]
  cores: (number | null)[][]
  temperature_c: (number | null)[]
  power_w: (number | null)[]
  memory_used: (number | null)[]
  rx_bps: (number | null)[]
  tx_bps: (number | null)[]
  undervoltage: boolean[]
  offset_ns: (number | null)[]
  delay_ns: (number | null)[]
  drift_in_ppm: (number | null)[]
  drift_out_ppm: (number | null)[]
  xruns: (number | null)[]
  resyncs: (number | null)[]
}

/** One line of the services' logs (seconds since 1970). */
export interface LogLine {
  t: number
  service: string
  level: 'error' | 'warn' | 'info' | 'debug' | 'trace'
  target: string
  message: string
}

export const getState = (): Promise<State> => request('/api/state')
export const getLogs = (since: number, until?: number, limit = 1000): Promise<{ lines: LogLine[]; limit: number }> =>
  request(`/api/logs?since=${since}${until === undefined ? '' : `&until=${until}`}&limit=${limit}`)
/** Peak dBFS per channel; null is digital silence. */
export interface Levels {
  rx: (number | null)[]
  tx: (number | null)[]
}
export const getLevels = (): Promise<Levels> => request('/api/levels')
export const getHistory = (since = 0): Promise<History> => request(`/api/history?since=${since}`)
export const login = (password: string) => request('/api/login', { password })
export const logout = () => request('/api/logout', {})
export const control = (body: object) => request('/api/control', body)
