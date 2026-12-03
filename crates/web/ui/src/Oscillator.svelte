<script lang="ts">
  import { control, type Audio } from './api'
  import { fixed } from './format'
  import { t } from './i18n'

  let { audio, enabled, onerror }: { audio: Audio; enabled: boolean; onerror: (message: string) => void } = $props()

  // The switch and the outputs move at once; the device follows within a poll.
  let toneWanted = $state<{ on: boolean; channels: number[]; dbfs: number } | null>(null)
  let toneOn = $derived(toneWanted?.on ?? !!audio?.tone.on)
  let toneDb = $derived(toneWanted?.dbfs ?? audio?.tone.dbfs ?? 0)
  let toneChannels = $derived(toneWanted?.channels ?? audio?.tone.channels ?? [])
  const same = (a: number[], b: number[]) => a.length === b.length && a.every((x, i) => x === b[i])
  $effect(() => {
    if (audio && toneWanted && toneWanted.on === audio.tone.on && same(toneWanted.channels, audio.tone.channels) && toneWanted.dbfs === audio.tone.dbfs) toneWanted = null
  })
  async function setTone(on: boolean, channels = toneChannels, dbfs = toneDb) {
    toneWanted = { on, channels, dbfs }
    onerror('')
    try {
      await control({ cmd: 'set_tone', on, channels, dbfs })
    } catch (e) {
      toneWanted = null
      onerror((e as Error).message)
    }
  }
  // Kept within -60 and 0; an empty box goes back to the current level.
  function setLevel(box: HTMLInputElement) {
    const typed = box.valueAsNumber
    const db = Number.isNaN(typed) ? toneDb : Math.min(0, Math.max(-60, typed))
    box.value = String(db)
    if (db !== toneDb) setTone(toneOn, toneChannels, db)
  }
  let allOutputs = $derived(audio ? audio.tx.map((_, i) => i + 1) : [])
  let toAll = $derived(same(toneChannels, allOutputs))
  let toneWhere = $derived(toAll ? t.allOutputs.toLowerCase() : toneChannels.map((n) => audio?.tx[n - 1]?.name ?? String(n)).join(', '))
</script>

<section class="card">
  <h2 class="card-title">{t.oscillator}</h2>
  <button
    class="group inline-flex cursor-pointer items-center gap-3 disabled:cursor-not-allowed disabled:opacity-60"
    role="switch"
    aria-checked={toneOn}
    aria-label={t.oscillator}
    disabled={!enabled}
    onclick={() => setTone(!toneOn)}
  >
    <span class="relative h-6 w-11 rounded-full transition-colors duration-150 {toneOn ? 'bg-accent' : 'bg-line'}">
      <span class="absolute top-0.5 left-0.5 size-5 rounded-full bg-white shadow transition-transform duration-150 {toneOn ? 'translate-x-5' : ''}"></span>
    </span>
    <span class="font-semibold {toneOn ? 'text-accent' : 'text-muted'}">{toneOn ? t.oscillatorOn : t.oscillatorOff}</span>
  </button>
  <label class="mt-3 flex items-center gap-2 text-sm">
    <span class="text-muted">{t.toneLevel}</span>
    <input
      type="number"
      class="field w-24"
      min="-60"
      max="0"
      step="1"
      value={toneDb}
      aria-label={t.oscillatorLevel}
      disabled={!enabled}
      onchange={(e) => setLevel(e.currentTarget)}
    />
    <span class="text-muted">dBFS</span>
  </label>
  <div class="mt-3 flex flex-wrap gap-1" role="group" aria-label={t.oscillatorOutputs}>
    <button
      class="h-7 rounded border px-2 text-sm disabled:cursor-not-allowed disabled:opacity-60 {toAll ? 'border-accent bg-accent text-on-accent' : 'border-line bg-panel text-muted'}"
      aria-pressed={toAll}
      disabled={!enabled}
      onclick={() => setTone(toneOn, allOutputs)}
    >{t.allOutputs}</button>
    {#each allOutputs as n}
      {@const on = toneChannels.includes(n)}
      <button
        class="h-7 w-9 rounded border font-mono text-xs tabular-nums disabled:cursor-not-allowed disabled:opacity-60 {!on ? 'border-line bg-panel text-muted' : toAll ? 'border-accent/40 bg-accent/15 text-accent' : 'border-accent bg-accent text-on-accent'}"
        aria-pressed={on}
        aria-label="{t.output} {audio.tx[n - 1].name}"
        disabled={!enabled}
        onclick={() => setTone(toneOn, [n])}
      >{audio.tx[n - 1].name}</button>
    {/each}
  </div>
  <p class="mt-2 mb-0 text-sm"><span class="text-muted">{t.toneOn}</span> <b class={toneOn ? 'text-accent' : ''}>{toneWhere}</b></p>
  <p class="mt-2 mb-0 text-sm text-muted">{t.oscillatorHint.replace('{hz}', fixed(audio.tone.hz, 0))}</p>
</section>
