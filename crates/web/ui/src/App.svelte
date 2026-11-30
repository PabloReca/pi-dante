<script lang="ts">
  import { ApiError, control, getState, login, logout, type Channel, type Mode, type State, type Stream } from './api'
  import { bits, bytes, clockTime, duration, fixed, identity } from './format'
  import { t } from './i18n'
  import Meter from './Meter.svelte'

  const MODES: Mode[] = ['usb', 'loopback', 'tone']

  let data = $state<State | null>(null)
  let offline = $state(false)
  let message = $state('')
  let busy = $state(false)
  let password = $state('')
  let loginError = $state('')
  let dialog: HTMLDialogElement

  let canEdit = $derived(!!data?.auth.logged_in && !busy)
  let audio = $derived(data?.audio ?? null)
  let sys = $derived(data?.system ?? null)
  let clock = $derived(data?.clock ?? null)
  // The audio keeps its last clock, so it alone cannot tell that the leader is gone.
  let locked = $derived(!!audio?.clock_ready && ['Slave', 'Master'].includes(clock?.port_state ?? ''))

  async function refresh() {
    try {
      data = await getState()
      offline = false
    } catch {
      offline = true
    }
  }

  $effect(() => {
    let stopped = false
    const loop = async () => {
      while (!stopped) {
        await refresh()
        await new Promise((r) => setTimeout(r, document.hidden ? 5000 : 300))
      }
    }
    loop()
    return () => (stopped = true)
  })

  async function send(body: object) {
    busy = true
    message = ''
    try {
      await control(body)
    } catch (e) {
      message = (e as Error).message
    }
    busy = false
    await refresh()
  }

  async function submit(e: Event) {
    e.preventDefault()
    loginError = ''
    try {
      await login(password)
      dialog.close()
      await refresh()
    } catch (e) {
      const status = e instanceof ApiError ? e.status : 0
      loginError = status === 401 ? t.wrongPassword : status === 429 ? t.tooMany : (e as Error).message
    }
    password = ''
  }

  async function leave() {
    await logout().catch(() => {})
    await refresh()
  }

  const key = (device: string, channel: string) => JSON.stringify([device, channel])

  function choose(rx: number, value: string) {
    if (!value) return send({ cmd: 'unsubscribe', rx })
    const [device, channel] = JSON.parse(value)
    return send({ cmd: 'subscribe', rx, channel, device })
  }

  /** The chosen source may be off the network, so it may be missing from the list. */
  const missing = (c: Channel) =>
    !!c.source && !audio!.devices.some((d) => d.name === c.source!.device && d.channels.includes(c.source!.channel))

  function setMode(mode: Mode, select: HTMLSelectElement) {
    if (confirm(t.confirmMode)) send({ cmd: 'set_mode', mode })
    else select.value = audio!.mode
  }

  const portState = (s: string | null) =>
    s === 'Slave' ? t.following : s === 'Listening' ? t.listening : s === 'Master' ? t.leading : (s ?? '–')

  const streamState = (s: Stream) => (s.active ? t.streaming : s.open ? t.idle : t.notOpen)
  const average = (v: number[]) => v.reduce((a, b) => a + b, 0) / (v.length || 1)

  let alerts = $derived.by(() => {
    const x = sys?.throttled
    if (!x) return []
    const out = [x.undervoltage && t.undervoltage, x.hot && t.hot, (x.throttled || x.frequency_capped) && t.slowed].filter(Boolean)
    return out.length || !x.since_boot ? out : [t.past]
  })
</script>

<header>
  <h1>{audio?.name ?? 'pi-dante'}</h1>
  {#if audio}
    <span class="pill" class:ok={locked} class:bad={!locked}>{locked ? t.locked : t.noClock}</span>
  {/if}
  <span class="grow"></span>
  {#if data?.auth.logged_in}
    <button onclick={leave}>{t.logout}</button>
  {:else if data?.auth.password_set}
    <button class="primary" onclick={() => dialog.showModal()}>{t.login}</button>
  {/if}
</header>

{#if offline}<p class="notice bad" role="alert">{t.offline}</p>{/if}
{#if message}<p class="notice bad" role="alert">{message}</p>{/if}
{#each alerts as a}<p class="notice warn" role="alert">{a}</p>{/each}
{#if data && !data.auth.password_set}
  <p class="notice">{t.noPassword}</p>
{:else if data && !data.auth.logged_in}
  <p class="notice">{t.loginHint}</p>
{/if}

{#if data}
  <main>
    <section class="wide">
      <h2>{t.inputs}</h2>
      {#if audio}
        {#each audio.rx as c, i}
          <div class="row">
            <span class="name">{c.name}</span>
            <select
              aria-label="{t.source} {c.name}"
              disabled={!canEdit}
              value={c.source ? key(c.source.device, c.source.channel) : ''}
              onchange={(e) => choose(i + 1, e.currentTarget.value)}
            >
              <option value="">{t.none}</option>
              {#if missing(c)}
                <option value={key(c.source!.device, c.source!.channel)}>{c.source!.device} · {c.source!.channel}</option>
              {/if}
              {#each audio.devices as d}
                <optgroup label={d.name}>
                  {#each d.channels as ch}<option value={key(d.name, ch)}>{d.name} · {ch}</option>{/each}
                </optgroup>
              {/each}
            </select>
            <span class="state {c.source?.state ?? ''}">{c.source ? t[c.source.state] : ''}</span>
            <Meter db={c.peak_db} label="{t.input} {c.name} {t.level}" />
          </div>
        {/each}
      {:else}
        <p class="muted">{t.audioDown}</p>
      {/if}
    </section>

    {#if audio}
      <section class="wide">
        <h2>{t.outputs}</h2>
        {#each audio.tx as c}
          <div class="row">
            <span class="name">{c.name}</span>
            <span class="grow"></span>
            <Meter db={c.peak_db} label="{t.output} {c.name} {t.level}" />
          </div>
        {/each}
        <p class="muted">{t.outputsHint}</p>
      </section>

      <section>
        <h2>{t.mode}</h2>
        <div class="line">
          <select aria-label={t.mode} disabled={!canEdit} value={audio.mode} onchange={(e) => setMode(e.currentTarget.value as Mode, e.currentTarget)}>
            {#each MODES as m}<option value={m}>{t[m]}</option>{/each}
          </select>
          <button disabled={!canEdit} onclick={() => confirm(t.confirmRestart) && send({ cmd: 'restart' })}>{t.restart}</button>
        </div>
        <p class="muted">{t.modeHint}</p>
        <dl>
          <dt>{t.latency}</dt><dd>{fixed(audio.latency_ms, 1)} ms</dd>
          <dt>{t.uptime}</dt><dd>{duration(audio.uptime_s)}</dd>
        </dl>
      </section>
    {/if}

    <section>
      <h2>{t.clock}</h2>
      {#if clock}
        <dl>
          <dt>{t.state}</dt><dd>{portState(clock.port_state)}</dd>
          <dt>{t.leader}</dt><dd class="mono">{clock.port_state === 'Slave' ? identity(clock.leader) : '–'}</dd>
          <dt>{t.offset}</dt><dd>{clock.port_state === 'Slave' ? clockTime(clock.offset) : '–'}</dd>
          <dt>{t.delay}</dt><dd>{clock.port_state === 'Slave' ? clockTime(clock.delay) : '–'}</dd>
        </dl>
      {:else}
        <p class="muted">{t.clockDown}</p>
      {/if}
    </section>

    {#if audio?.usb}
      <section>
        <h2>{t.usbAudio}</h2>
        {#each [[t.fromComputer, audio.usb.capture], [t.toComputer, audio.usb.playback]] as [label, s]}
          {@const stream = s as Stream}
          <dl>
            <dt>{label}</dt><dd>{streamState(stream)}</dd>
            <dt>{t.drift}</dt><dd>{stream.active ? `${fixed(stream.drift_ppm, 1)} ppm` : '–'}</dd>
            <dt>{t.resyncs}</dt><dd>{stream.resyncs}</dd>
            <dt>{t.xruns}</dt><dd>{stream.xruns}</dd>
          </dl>
        {/each}
      </section>
    {/if}

    {#if sys}
      <section>
        <h2>{t.device}</h2>
        <dl>
          {#if sys.cores.length}
            <dt>{t.processor}</dt>
            <dd>
              <span class="cores" aria-hidden="true">{#each sys.cores as c}<i style:height="{Math.max(6, c)}%"></i>{/each}</span>
              {fixed(average(sys.cores), 0)} %
            </dd>
            <dt>{t.frequency}</dt>
            <dd>
              {sys.cpu_mhz ? `${sys.cpu_mhz} MHz` : '–'}
            </dd>
          {/if}
          {#if sys.memory}<dt>{t.memory}</dt><dd>{bytes(sys.memory.used)} / {bytes(sys.memory.total)}</dd>{/if}
          {#if sys.disk}<dt>{t.disk}</dt><dd>{bytes(sys.disk.used)} / {bytes(sys.disk.total)}</dd>{/if}
          {#if sys.temperature_c !== null}<dt>{t.temperature}</dt><dd>{fixed(sys.temperature_c, 1)} °C</dd>{/if}
          {#if sys.fan_rpm !== null}<dt>{t.fan}</dt><dd>{fixed(sys.fan_rpm, 0)} rpm</dd>{/if}
          {#if sys.power_w !== null}<dt>{t.power}</dt><dd>{fixed(sys.power_w, 1)} W</dd>{/if}
          {#if sys.uptime_s !== null}<dt>{t.uptime}</dt><dd>{duration(sys.uptime_s)}</dd>{/if}
        </dl>
        {#if sys.model}<p class="muted">{sys.model}</p>{/if}
      </section>

      <section>
        <h2>{t.network}</h2>
        {#each sys.network as n}
          <dl>
            <dt class="mono">{n.name}</dt>
            <dd>{n.up ? `${n.address ?? '–'}${n.mbps ? ` · ${n.mbps} Mb/s` : ''}` : t.down}</dd>
            {#if n.up}
              <dt>↓ / ↑</dt><dd>{bits(n.rx_bps)} / {bits(n.tx_bps)}</dd>
              <dt>{t.errors}</dt><dd>{n.errors}</dd>
            {/if}
          </dl>
        {/each}
      </section>
    {/if}
  </main>
  <footer>pi-dante {data.version} · {t.unofficial}</footer>
{/if}

<dialog bind:this={dialog} aria-label={t.login}>
  <form onsubmit={submit}>
    <label>{t.password}<input type="password" autocomplete="current-password" bind:value={password} required /></label>
    {#if loginError}<p class="notice bad" role="alert">{loginError}</p>{/if}
    <div class="line end">
      <button type="button" onclick={() => dialog.close()}>{t.cancel}</button>
      <button class="primary">{t.login}</button>
    </div>
  </form>
</dialog>
