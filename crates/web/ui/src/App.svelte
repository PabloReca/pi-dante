<script lang="ts">
  import { ApiError, control, getState, login, logout, type State, type Stream } from './api'
  import { duration, fixed } from './format'
  import { t } from './i18n'
  import Meters from './Meters.svelte'
  import Monitor from './Monitor.svelte'
  import Confirm, { ask } from './Confirm.svelte'
  import Logo from './Logo.svelte'

  let data = $state<State | null>(null)
  const TABS = ['audio', 'meters', 'monitor'] as const
  type Tab = (typeof TABS)[number]
  const tabOf = (): Tab => TABS.find((x) => location.hash === `#${x}`) ?? 'audio'
  const tabName = (x: Tab) => (x === 'audio' ? t.tabAudio : x === 'meters' ? t.tabMeters : t.tabMonitor)
  let tab = $state<Tab>(tabOf())
  $effect(() => {
    const follow = () => (tab = tabOf())
    addEventListener('hashchange', follow)
    return () => removeEventListener('hashchange', follow)
  })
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

  let rxCount = $state<number | null>(null)
  let txCount = $state<number | null>(null)
  let maxCount = $derived(audio ? (audio.usb ? audio.max_usb_channels : audio.max_channels) : 0)
  let countsChanged = $derived(
    !!audio && rxCount !== null && txCount !== null && (rxCount !== audio.rx.length || txCount !== audio.tx.length),
  )
  let countsValid = $derived(
    rxCount !== null && txCount !== null && rxCount >= 0 && txCount >= 0 && rxCount <= maxCount && txCount <= maxCount && rxCount + txCount > 0,
  )
  // Follow the device until the user edits a field.
  let countsEdited = $state(false)
  $effect(() => {
    if (audio && !countsEdited) {
      rxCount = audio.rx.length
      txCount = audio.tx.length
    }
  })

  async function setChannels() {
    if (!(await ask(t.confirmChannels, t.apply))) return
    await send({ cmd: 'set_channels', rx: rxCount, tx: txCount })
    countsEdited = false
  }

  // The switch and the outputs move at once; the device follows within a poll.
  let toneWanted = $state<{ on: boolean; channels: number[] } | null>(null)
  let toneOn = $derived(toneWanted?.on ?? !!audio?.tone.on)
  let toneChannels = $derived(toneWanted?.channels ?? audio?.tone.channels ?? [])
  const same = (a: number[], b: number[]) => a.length === b.length && a.every((x, i) => x === b[i])
  $effect(() => {
    if (audio && toneWanted && toneWanted.on === audio.tone.on && same(toneWanted.channels, audio.tone.channels)) toneWanted = null
  })
  async function setTone(on: boolean, channels = toneChannels) {
    toneWanted = { on, channels }
    message = ''
    try {
      await control({ cmd: 'set_tone', on, channels })
    } catch (e) {
      toneWanted = null
      message = (e as Error).message
    }
  }
  let allOutputs = $derived(audio ? audio.tx.map((_, i) => i + 1) : [])
  let toAll = $derived(same(toneChannels, allOutputs))
  // From "All", a click picks only that output; then clicks add or remove outputs.
  function toggleOutput(n: number) {
    if (toAll) return setTone(toneOn, [n])
    const next = toneChannels.includes(n) ? toneChannels.filter((x) => x !== n) : [...toneChannels, n].sort((a, b) => a - b)
    if (next.length) setTone(toneOn, next)
  }
  let toneWhere = $derived(toAll ? t.allOutputs.toLowerCase() : toneChannels.map((n) => audio?.tx[n - 1]?.name ?? String(n)).join(', '))


  const streamState = (s: Stream) => (s.active ? t.streaming : s.open ? t.idle : t.notOpen)

  let alerts = $derived.by(() => {
    const x = sys?.throttled
    if (!x) return []
    const out = [x.undervoltage && t.undervoltage, x.hot && t.hot, (x.throttled || x.frequency_capped) && t.slowed].filter(Boolean)
    return out.length || !x.since_boot ? out : [t.past]
  })
</script>

<div class="mx-auto max-w-6xl p-4">
  <header class="mb-4 flex items-center gap-3">
    <Logo class="size-9 shrink-0" />
    <h1 class="m-0 text-2xl font-bold [overflow-wrap:anywhere]">{audio?.name ?? 'pi-dante'}</h1>
    {#if audio}
      <span class="rounded-full border px-2.5 py-0.5 text-sm {locked ? 'text-ok' : 'text-bad'}">{locked ? t.locked : t.noClock}</span>
    {/if}
    <span class="grow"></span>
    {#if data?.auth.logged_in}
      <button class="btn" onclick={leave}>{t.logout}</button>
    {:else if data?.auth.password_set}
      <button class="btn btn-primary" onclick={() => dialog.showModal()}>{t.login}</button>
    {/if}
  </header>

  {#if offline}<p class="notice border-l-bad" role="alert">{t.offline}</p>{/if}
  {#if message}<p class="notice border-l-bad" role="alert">{message}</p>{/if}
  {#each alerts as a}<p class="notice border-l-warn" role="alert">{a}</p>{/each}
  {#if data && !data.auth.password_set}
    <p class="notice">{t.noPassword}</p>
  {:else if data && !data.auth.logged_in}
    <p class="notice">{t.loginHint}</p>
  {/if}

  {#if data}
    <div class="mb-4 flex gap-1 border-b border-line" role="tablist">
      {#each TABS as x}
        <a
          role="tab"
          href="#{x}"
          aria-selected={tab === x}
          class="-mb-px border-b-2 px-4 py-2 no-underline {tab === x ? 'border-accent text-ink' : 'border-transparent text-muted hover:text-ink'}"
        >{tabName(x)}</a>
      {/each}
    </div>

    <div hidden={tab !== 'monitor'}><Monitor {data} /></div>
    {#if !audio}
      <p class="notice border-l-bad" hidden={tab === 'monitor'}>{t.audioDown}</p>
    {:else}
      <div hidden={tab !== 'meters'}><Meters {audio} /></div>
      <main class="grid gap-4" hidden={tab !== 'audio'}>
        <div class="grid items-stretch gap-4 md:grid-cols-2">
          <section class="card">
            <h2 class="card-title">{t.oscillator}</h2>
            <button
              class="group inline-flex cursor-pointer items-center gap-3 disabled:cursor-not-allowed disabled:opacity-60"
              role="switch"
              aria-checked={toneOn}
              aria-label={t.oscillator}
              disabled={!data.auth.logged_in}
              onclick={() => setTone(!toneOn)}
            >
              <span class="relative h-6 w-11 rounded-full transition-colors duration-150 {toneOn ? 'bg-accent' : 'bg-line'}">
                <span class="absolute top-0.5 left-0.5 size-5 rounded-full bg-white shadow transition-transform duration-150 {toneOn ? 'translate-x-5' : ''}"></span>
              </span>
              <span class="font-semibold {toneOn ? 'text-accent' : 'text-muted'}">{toneOn ? t.oscillatorOn : t.oscillatorOff}</span>
            </button>
            <div class="mt-3 flex flex-wrap gap-1" role="group" aria-label={t.oscillatorOutputs}>
              <button
                class="h-7 rounded border px-2 text-sm disabled:cursor-not-allowed disabled:opacity-60 {toAll ? 'border-accent bg-accent text-on-accent' : 'border-line bg-panel text-muted'}"
                aria-pressed={toAll}
                disabled={!data.auth.logged_in}
                onclick={() => setTone(toneOn, allOutputs)}
              >{t.allOutputs}</button>
              {#each allOutputs as n}
                {@const on = toneChannels.includes(n)}
                <button
                  class="h-7 w-9 rounded border font-mono text-xs tabular-nums disabled:cursor-not-allowed disabled:opacity-60 {on ? 'border-accent bg-accent text-on-accent' : 'border-line bg-panel text-muted'}"
                  aria-pressed={on}
                  aria-label="{t.output} {audio.tx[n - 1].name}"
                  disabled={!data.auth.logged_in}
                  onclick={() => toggleOutput(n)}
                >{audio.tx[n - 1].name}</button>
              {/each}
            </div>
            <p class="mt-2 mb-0 text-sm"><span class="text-muted">{t.toneOn}</span> <b class={toneOn ? 'text-accent' : ''}>{toneWhere}</b></p>
            <p class="mt-2 mb-0 text-sm text-muted">{t.oscillatorHint.replace('{hz}', fixed(audio.tone.hz, 0)).replace('{db}', fixed(audio.tone.dbfs, 0))}</p>
          </section>

          <section class="card">
            <h2 class="card-title">{t.channels}</h2>
            <div class="flex flex-wrap items-end gap-2">
              <label class="grid gap-1 text-sm text-muted">{t.rxCount}<input class="field w-24" type="number" min="0" max={maxCount} step="1" disabled={!canEdit} bind:value={rxCount} oninput={() => (countsEdited = true)} /></label>
              <label class="grid gap-1 text-sm text-muted">{t.txCount}<input class="field w-24" type="number" min="0" max={maxCount} step="1" disabled={!canEdit} bind:value={txCount} oninput={() => (countsEdited = true)} /></label>
              <button class="btn btn-primary" disabled={!canEdit || !countsChanged || !countsValid} onclick={setChannels}>{t.apply}</button>
            </div>
            <p class="mt-3 mb-0 text-sm text-muted">{t.channelsHint.replace('{max}', String(audio.max_channels)).replace('{usb}', String(audio.max_usb_channels))}</p>
          </section>

          {#if audio.usb}
            <section class="card">
              <h2 class="card-title">{t.usbAudio}</h2>
              <table class="w-full text-sm tabular-nums">
                <thead>
                  <tr class="text-left text-muted">
                    <th class="pb-1 font-normal"></th>
                    <th class="pb-1 text-right font-semibold text-ink">{t.fromComputer}</th>
                    <th class="pb-1 text-right font-semibold text-ink">{t.toComputer}</th>
                  </tr>
                </thead>
                <tbody>
                  {#each [[t.state, streamState], [t.drift, (x: Stream) => (x.active ? `${fixed(x.drift_ppm, 1)} ppm` : '–')], [t.resyncs, (x: Stream) => String(x.resyncs)], [t.xruns, (x: Stream) => String(x.xruns)]] as [label, show]}
                    {@const f = show as (x: Stream) => string}
                    <tr>
                      <th class="py-0.5 text-left font-normal text-muted">{label}</th>
                      <td class="py-0.5 text-right">{f(audio.usb.capture)}</td>
                      <td class="py-0.5 text-right">{f(audio.usb.playback)}</td>
                    </tr>
                  {/each}
                </tbody>
              </table>
            </section>
          {/if}
          <section class="card">
            <h2 class="card-title">{t.audioCard}</h2>
            <dl class="kv mb-3">
              <dt>{t.latency}</dt><dd>{fixed(audio.latency_ms, 1)} ms</dd>
              <dt>{t.uptime}</dt><dd>{duration(audio.uptime_s)}</dd>
            </dl>
            <button class="btn" disabled={!canEdit} onclick={async () => (await ask(t.confirmRestart, t.restart)) && send({ cmd: 'restart' })}>{t.restart}</button>
          </section>
        </div>

        <section class="card">
          <h2 class="card-title">{t.outputs}</h2>
          <p class="m-0">{audio.tx.length ? t.outputsCount.replace('{n}', String(audio.tx.length)).replace('{last}', audio.tx[audio.tx.length - 1].name) : t.noChannels}</p>
          <p class="mt-2 mb-0 text-sm text-muted">{t.outputsHint}</p>
        </section>
      </main>
    {/if}
    <footer class="my-5 text-center text-sm text-muted">pi-dante {data.version} · {t.unofficial}</footer>
  {/if}
</div>

<Confirm />

<dialog bind:this={dialog} aria-label={t.login}>
  <form class="grid gap-4" onsubmit={submit}>
    <label class="grid gap-1">{t.password}<input class="field" type="password" autocomplete="current-password" bind:value={password} required /></label>
    {#if loginError}<p class="notice m-0 border-l-bad" role="alert">{loginError}</p>{/if}
    <div class="flex justify-end gap-2">
      <button class="btn" type="button" onclick={() => dialog.close()}>{t.cancel}</button>
      <button class="btn btn-primary">{t.login}</button>
    </div>
  </form>
</dialog>
