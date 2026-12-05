<script lang="ts">
  import type { Audio } from './api'
  import { fixed } from './format'
  import { t } from './i18n'
  import { LATENCY_LIMIT_MS, LATENCY_MIN_MS, unsupported } from './listen'
  import { listening } from './listening.svelte'

  let { audio, loggedIn }: { audio: Audio; loggedIn: boolean } = $props()

  const notSupported = unsupported()
  const l = listening
  const clock = (unix: number) => new Date(unix * 1000).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })
  // A choice that does not exist (at first, or after a change of channel counts) goes back to
  // the first channel, or to none on the right.
  const exists = (v: string) => /^(rx|tx)[1-9]/.test(v) && (v.startsWith('rx') ? audio.rx : audio.tx).length >= Number(v.slice(2))
  $effect(() => {
    if (!exists(l.left)) l.left = audio.rx.length ? 'rx1' : 'tx1'
    if (l.right && !exists(l.right)) l.right = ''
  })
  let other = $derived(!l.listener && audio.monitor ? audio.monitor : null)
  let blocked = $derived(l.stopped?.reason === 'network' || l.stopped?.reason === 'latency')

  let reason = $derived.by(() => {
    const s = l.stopped
    if (!s) return ''
    switch (s.reason) {
      case 'taken':
        return t.listenTaken.replace('{who}', s.who).replace('{time}', clock(s.at))
      case 'network':
        return t.listenNetwork.replace('{ms}', Number.isFinite(s.p95) ? fixed(s.p95, 1) : '∞').replace('{max}', String(l.maxLatencyMs))
      case 'latency':
        return t.listenTooLate.replace('{ms}', fixed(s.ms, 0)).replace('{max}', String(l.maxLatencyMs))
      case 'audio':
        return t.listenAudio
      case 'logout':
        return t.listenLoggedOut
      case 'error':
        return s.message
      default:
        return ''
    }
  })
</script>

{#snippet options(includeNone: boolean)}
  {#if includeNone}<option value="">{t.listenNone}</option>{/if}
  {#if audio.rx.length}
    <optgroup label={t.inputs}>
      {#each audio.rx as c, i}<option value="rx{i + 1}">{t.input} {c.name}</option>{/each}
    </optgroup>
  {/if}
  {#if audio.tx.length}
    <optgroup label={t.outputs}>
      {#each audio.tx as c, i}<option value="tx{i + 1}">{t.output} {c.name}</option>{/each}
    </optgroup>
  {/if}
{/snippet}

<section class="card" aria-label={t.listen}>
  <h2 class="card-title">{t.listen}</h2>
  {#if notSupported}
    <p class="notice m-0 border-l-warn" role="alert">{notSupported === 'safari' ? t.listenSafari : t.listenBrowser}</p>
  {:else}
    <div class="flex flex-wrap items-end gap-2">
      <label class="grid gap-1 text-sm text-muted">{t.listenLeft}
        <select class="field" bind:value={l.left} disabled={!loggedIn || !!l.listener || blocked}>{@render options(false)}</select>
      </label>
      <label class="grid gap-1 text-sm text-muted">{t.listenRight}
        <select class="field" bind:value={l.right} disabled={!loggedIn || !!l.listener || blocked}>{@render options(true)}</select>
      </label>
      <label class="grid gap-1 text-sm text-muted">{t.listenMaxLatency}
        <span class="flex items-center gap-1.5">
          <input
            class="field w-20"
            type="number"
            min={LATENCY_MIN_MS}
            max={LATENCY_LIMIT_MS}
            step="10"
            value={l.maxLatencyMs}
            disabled={!loggedIn || !!l.listener}
            onchange={(e) => {
              const box = e.currentTarget
              if (!Number.isNaN(box.valueAsNumber)) l.setMaxLatency(box.valueAsNumber)
              box.value = String(l.maxLatencyMs)
            }}
          />
          <span class="text-ink">ms</span>
        </span>
      </label>
      {#if l.listener}
        <button class="btn btn-primary" onclick={() => l.listener?.stop()}>{t.listenStop}</button>
      {:else if blocked}
        <button class="btn" disabled={!loggedIn} onclick={() => l.start()}>{t.listenRetry}</button>
      {:else if other}
        <button class="btn btn-primary" disabled={!loggedIn} onclick={() => l.start()}>{t.listenTake}</button>
      {:else}
        <button class="btn btn-primary" disabled={!loggedIn} onclick={() => l.start()}>{t.listenStart}</button>
      {/if}
    </div>
    {#if !loggedIn}
      <p class="mt-3 mb-0 text-sm text-muted">{t.listenLogin}</p>
    {:else if other}
      <p class="mt-3 mb-0 text-sm">{t.listenInUse.replace('{who}', other.who).replace('{time}', clock(other.since))}</p>
    {/if}
    {#if reason}
      <p class="notice mt-3 mb-0 {blocked ? 'border-l-bad' : 'border-l-warn'}" role="alert">{reason}</p>
    {/if}
    {#if l.listener && l.stats}
      {@const stats = l.stats}
      <p class="mt-3 mb-0 text-sm tabular-nums" role="status">
        {#if stats.testing}{t.listenTesting} · {/if}
        {#if stats.latencyMs !== null}{t.listenLatency.replace('{ms}', fixed(stats.latencyMs, 0))}{/if}
        {#if stats.outputMs !== null}<span class="text-muted">({t.listenOutput.replace('{ms}', fixed(stats.outputMs, 0))})</span>{/if}
        · {fixed(stats.kbps / 1000, 1)} Mb/s · {t.listenLost.replace('{n}', String(stats.lost)).replace('{d}', String(stats.dropouts))}
      </p>
      {#if stats.warning}
        <p class="notice mt-3 mb-0 border-l-warn" role="alert">{t.listenBandwidth}</p>
      {/if}
    {/if}
  {/if}
</section>
