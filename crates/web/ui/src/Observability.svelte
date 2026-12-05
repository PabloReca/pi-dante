<script lang="ts">
  import { untrack } from 'svelte'
  import { getHistory, type History, type State } from './api'
  import Chart from './Chart.svelte'
  import Logs from './Logs.svelte'
  import TimePicker, { type Range } from './TimePicker.svelte'
  import { bits, bytes, clockTime, duration, fixed, identity } from './format'
  import { t } from './i18n'

  let { data }: { data: State } = $props()

  let range = $state<Range>({ last: 15 })
  const zoom = (from: number, to: number) => (range = { from: Math.floor(from), to: Math.ceil(to) })
  let history = $state<History | null>(null)
  let failed = $state(false)

  const KEYS = ['temperature_c', 'power_w', 'memory_used', 'rx_bps', 'tx_bps', 'undervoltage', 'offset_ns', 'delay_ns', 'drift_in_ppm', 'drift_out_ppm', 'xruns', 'resyncs'] as const

  /** Add the new points and drop those older than an hour. */
  function merge(old: History | null, add: History): History {
    if (!old || !old.t.length) return add
    const out = { ...old, cores: add.cores.map((c, i) => [...(old.cores[i] ?? old.t.map(() => null)), ...c]) } as History
    out.t = [...old.t, ...add.t]
    for (const k of KEYS) (out as any)[k] = [...(old as any)[k], ...(add as any)[k]]
    const from = out.t.findIndex((x) => x > out.t[out.t.length - 1] - 3600)
    if (from > 0) {
      out.t = out.t.slice(from)
      out.cores = out.cores.map((c) => c.slice(from))
      for (const k of KEYS) (out as any)[k] = (out as any)[k].slice(from)
    }
    return out
  }

  $effect(() => {
    let stopped = false
    const loop = async () => {
      while (!stopped) {
        try {
          // Untracked: reading it must not restart this loop every time it changes.
          const since = untrack(() => history?.t.at(-1) ?? 0)
          const add = await getHistory(since)
          history = untrack(() => merge(history, add))
          failed = false
        } catch {
          failed = true
        }
        await new Promise((r) => setTimeout(r, document.hidden ? 10000 : 2000))
      }
    }
    loop()
    return () => (stopped = true)
  })

  /** New events in each reading of a running count. The count starts again with the audio. */
  const added = (v: (number | null)[]) =>
    v.map((x, i) => {
      const before = v[i - 1]
      return x === null || before === null || before === undefined ? 0 : x >= before ? x - before : x
    })
  /** Adds events up in at most about 60 slots, so each bar can be seen. */
  function slots(t: number[], series: number[][]) {
    const size = Math.max(1, Math.ceil(((t.at(-1) ?? 0) - (t[0] ?? 0)) / 60))
    const out = { t: [] as number[], values: series.map(() => [] as number[]) }
    t.forEach((x, i) => {
      const start = x - (x % size)
      if (out.t.at(-1) !== start) {
        out.t.push(start)
        out.values.forEach((v) => v.push(0))
      }
      out.values.forEach((v, s) => (v[v.length - 1] += series[s][i]))
    })
    return out
  }

  /** Only the chosen range. */
  let view = $derived.by(() => {
    const h = history
    // Empty until the first answer: the charts are already in place, nothing moves later.
    if (!h || !h.t.length) return { t: [], cores: [[]], temperature: [], power: [], memory: [], rx: [], tx: [], offset: [], delay: [], driftIn: [], driftOut: [], xruns: [], resyncs: [], undervoltage: false } as { t: number[]; cores: (number | null)[][]; [k: string]: any }
    const newest = h.t[h.t.length - 1]
    const [a, b] = 'last' in range ? [newest - range.last * 60, newest] : [range.from, range.to]
    let from = h.t.findIndex((x) => x >= a)
    if (from < 0) from = h.t.length
    let to = h.t.findIndex((x) => x > b)
    if (to < 0) to = h.t.length
    const cut = <T,>(v: T[]) => v.slice(from, to)
    return {
      t: cut(h.t),
      cores: h.cores.map(cut),
      temperature: cut(h.temperature_c),
      power: cut(h.power_w),
      memory: cut(h.memory_used),
      rx: cut(h.rx_bps),
      tx: cut(h.tx_bps),
      offset: cut(h.offset_ns),
      delay: cut(h.delay_ns),
      driftIn: cut(h.drift_in_ppm),
      driftOut: cut(h.drift_out_ppm),
      xruns: cut(added(h.xruns)),
      resyncs: cut(added(h.resyncs)),
      undervoltage: cut(h.undervoltage).some(Boolean),
    }
  })

  let events = $derived(slots(view.t, [view.xruns, view.resyncs]))

  const ns = (v: number) => clockTime(v * 2 ** 32)
  const pct = (v: number) => `${fixed(v, 0)} %`
  // Neutral colours: red is kept for problems.
  const C = ['#2563eb', '#0d9488', '#d97706', '#7c3aed']
  let sys = $derived(data.system)
  let clock = $derived(data.clock)
  let audio = $derived(data.audio)
  let cpu = $derived(sys.cores.length ? sys.cores.reduce((a, b) => a + b, 0) / sys.cores.length : null)
  let net = $derived(sys.network.filter((n) => n.up).sort((a, b) => b.rx_bps + b.tx_bps - (a.rx_bps + a.tx_bps))[0])
  let following = $derived(clock?.port_state === 'Slave')
  let hasClock = $derived(['Slave', 'Master'].includes(clock?.port_state ?? ''))
  const portState = (s: string | null) =>
    s === 'Slave' ? t.following : s === 'Listening' ? t.listening : s === 'Master' ? t.leading : (s ?? '–')
</script>

<div class="mb-4 grid grid-cols-[repeat(auto-fit,minmax(9rem,1fr))] gap-2.5">
  <div class="grid gap-0.5 rounded-lg border border-line bg-panel px-3 py-2.5"><span class="text-xs text-muted">{t.clock}</span><b class="text-xl font-semibold {hasClock ? 'text-ok' : 'text-bad'}">{clock ? portState(clock.port_state) : t.noClock}</b></div>
  <div class="grid gap-0.5 rounded-lg border border-line bg-panel px-3 py-2.5"><span class="text-xs text-muted">{t.offset}</span><b class="text-xl font-semibold tabular-nums">{following ? clockTime(clock!.offset) : '–'}</b></div>
  <div class="grid gap-0.5 rounded-lg border border-line bg-panel px-3 py-2.5"><span class="text-xs text-muted">{t.processor}</span><b class="text-xl font-semibold tabular-nums">{cpu === null ? '–' : pct(cpu)}</b></div>
  <div class="grid gap-0.5 rounded-lg border border-line bg-panel px-3 py-2.5"><span class="text-xs text-muted">{t.temperature}</span><b class="text-xl font-semibold tabular-nums">{sys.temperature_c === null ? '–' : `${fixed(sys.temperature_c, 1)} °C`}</b></div>
  <div class="grid gap-0.5 rounded-lg border border-line bg-panel px-3 py-2.5"><span class="text-xs text-muted">{t.power}</span><b class="text-xl font-semibold tabular-nums">{sys.power_w === null ? '–' : `${fixed(sys.power_w, 1)} W`}</b></div>
  <div class="grid gap-0.5 rounded-lg border border-line bg-panel px-3 py-2.5"><span class="text-xs text-muted">{t.network}</span><b class="text-xl font-semibold tabular-nums">{net ? `${bits(net.rx_bps)} ↓` : '–'}</b></div>
</div>

{#if !clock}<p class="notice border-l-bad" role="alert">{t.clockDown}</p>{/if}

<div class="mb-3 flex flex-wrap items-center gap-2">
  <TimePicker bind:range oldest={history?.t[0] ?? 0} newest={history?.t.at(-1) ?? Math.floor(Date.now() / 1000)} />
  {#if !history?.t.length && !failed}<span class="text-sm text-muted">{t.collecting}</span>{/if}
  {#if view.undervoltage}<span class="ml-auto rounded-full border px-2.5 py-0.5 text-sm text-bad">{t.undervoltage}</span>{/if}
</div>

{#if failed && !history}
  <p class="notice border-l-bad" role="alert">{t.noHistory}</p>
{:else}
  <div class="grid grid-cols-[repeat(auto-fit,minmax(min(24rem,100%),1fr))] gap-3">
    <Chart onzoom={zoom} title={t.clockOffset} t={view.t} lines={[{ label: t.offset, color: C[0] }]} values={[view.offset]} format={ns} />
    <Chart onzoom={zoom} title={t.delay} t={view.t} lines={[{ label: t.delay, color: C[1] }]} values={[view.delay]} format={ns} min={0} />
    <Chart
      onzoom={zoom}
      title={t.usbDrift}
      t={view.t}
      lines={[{ label: t.fromComputer, color: C[0] }, { label: t.toComputer, color: C[1] }]}
      values={[view.driftIn, view.driftOut]}
      format={(v) => `${fixed(v, 1)} ppm`}
    />
    <Chart
      onzoom={zoom}
      title={t.usbEvents}
      t={events.t}
      lines={[{ label: t.xruns, color: C[3], bars: -1 }, { label: t.resyncs, color: C[2], bars: 1 }]}
      values={events.values}
      format={(v) => fixed(v, 0)}
      min={0}
      integer
    />
    <Chart
      onzoom={zoom}
      title={t.processor}
      t={view.t}
      lines={view.cores.map((_, i) => ({ label: `${t.core} ${i}`, color: C[i % 4] }))}
      values={view.cores}
      format={pct}
      min={0}
      max={100}
    />
    <Chart onzoom={zoom} title={t.temperature} t={view.t} lines={[{ label: t.temperature, color: C[2] }]} values={[view.temperature]} format={(v) => `${fixed(v, 0)} °C`} soft={[30, 85]} />
    <Chart onzoom={zoom} title={t.power} t={view.t} lines={[{ label: t.power, color: C[1] }]} values={[view.power]} format={(v) => `${fixed(v, 1)} W`} min={0} />
    <Chart
      onzoom={zoom}
      title={t.network}
      t={view.t}
      lines={[{ label: '↓', color: C[0] }, { label: '↑', color: C[1] }]}
      values={[view.rx, view.tx]}
      format={bits}
      min={0}
    />
    <Chart onzoom={zoom} title={t.memory} t={view.t} lines={[{ label: t.memory, color: C[1] }]} values={[view.memory]} format={bytes} min={0} max={sys.memory?.total} />
  </div>
{/if}

<Logs {range} />

<section class="card mt-4">
  <h2 class="card-title">{t.device}</h2>
  <dl class="kv">
    {#if sys.model}<dt>{t.model}</dt><dd>{sys.model}</dd>{/if}
    {#if sys.kernel}<dt>{t.kernel}</dt><dd class="font-mono text-sm">{sys.kernel}</dd>{/if}
    {#if sys.uptime_s !== null}<dt>{t.uptime}</dt><dd>{duration(sys.uptime_s)}</dd>{/if}
    {#if sys.cpu_mhz}<dt>{t.frequency}</dt><dd>{sys.cpu_mhz} MHz</dd>{/if}
    {#if sys.memory}<dt>{t.memory}</dt><dd>{bytes(sys.memory.used)} / {bytes(sys.memory.total)}</dd>{/if}
    {#if sys.disk}<dt>{t.disk}</dt><dd>{bytes(sys.disk.used)} / {bytes(sys.disk.total)}</dd>{/if}
    {#if sys.fan_rpm !== null}<dt>{t.fan}</dt><dd>{fixed(sys.fan_rpm, 0)} rpm</dd>{/if}
    {#if clock}
      <dt>{t.leader}</dt><dd class="font-mono text-sm">{following ? identity(clock.leader) : '–'}</dd>
      <dt>{t.delay}</dt><dd>{following ? clockTime(clock.delay) : '–'}</dd>
    {/if}
    {#each sys.network as n}
      <dt class="font-mono text-sm">{n.name}</dt>
      <dd>{n.up ? `${n.address ?? '–'}${n.mbps ? ` · ${n.mbps} Mb/s` : ''} · ${n.errors} ${t.errors}` : t.down}</dd>
    {/each}
    {#if audio}<dt>{t.audioUptime}</dt><dd>{duration(audio.uptime_s)}</dd>{/if}
  </dl>
</section>
