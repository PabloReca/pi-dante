<script lang="ts">
  import type { Audio, Stream } from './api'
  import { ask } from './Confirm.svelte'
  import { duration, fixed } from './format'
  import { t } from './i18n'
  import Oscillator from './Oscillator.svelte'

  interface Props {
    audio: Audio
    loggedIn: boolean
    /** Logged in and not waiting for a change. */
    canEdit: boolean
    send: (body: object) => Promise<void>
    onerror: (message: string) => void
  }
  let { audio, loggedIn, canEdit, send, onerror }: Props = $props()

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

  const streamState = (s: Stream) => (s.active ? t.streaming : s.open ? t.idle : t.notOpen)
</script>

<div class="grid items-stretch gap-4 md:grid-cols-2">
  <Oscillator {audio} enabled={loggedIn} {onerror} />

  <section class="card">
    <h2 class="card-title">{t.channels}</h2>
    <div class="flex flex-wrap items-end gap-2">
      <label class="grid gap-1 text-sm text-muted">{t.rxCount}<input class="field w-24" type="number" min="0" max={maxCount} step="1" disabled={!canEdit} bind:value={rxCount} oninput={() => (countsEdited = true)} /></label>
      <label class="grid gap-1 text-sm text-muted">{t.txCount}<input class="field w-24" type="number" min="0" max={maxCount} step="1" disabled={!canEdit} bind:value={txCount} oninput={() => (countsEdited = true)} /></label>
      <button class="btn btn-primary" disabled={!canEdit || !countsChanged || !countsValid} onclick={setChannels}>{t.apply}</button>
    </div>
    <p class="mt-3 mb-0 text-sm text-muted">{(audio.max_usb_channels < audio.max_channels ? t.channelsHintUsb : t.channelsHint).replace('{max}', String(audio.max_channels)).replace('{usb}', String(audio.max_usb_channels))}</p>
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
