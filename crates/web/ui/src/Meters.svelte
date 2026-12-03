<script lang="ts">
  import type { Audio, Channel } from './api'
  import { t } from './i18n'
  import Meter from './Meter.svelte'

  let { audio }: { audio: Audio } = $props()
  const BANK = 8
  /** dB marks on the scale, as a share of the -60…0 range from the top. */
  const MARKS = [0, -6, -12, -24, -36, -48]

  const banks = (list: Channel[]) =>
    Array.from({ length: Math.ceil(list.length / BANK) }, (_, b) => ({ first: b * BANK, channels: list.slice(b * BANK, b * BANK + BANK) }))
</script>

{#snippet group(title: string, kind: string, list: Channel[])}
  <section class="card">
    <h2 class="card-title">{title}</h2>
    {#if list.length}
      <div class="flex flex-wrap gap-3">
        {#each banks(list) as bank}
          <div class="flex gap-1 rounded-md border border-line bg-bg/40 px-2 pt-1 pb-2" role="group" aria-label="{title} {bank.first + 1}–{bank.first + bank.channels.length}">
            <div class="relative mt-5 mb-6 w-6 text-right text-[10px] text-muted" aria-hidden="true">
              {#each MARKS as m}
                <span class="absolute right-0 -translate-y-1/2 tabular-nums" style:top="{(m / -60) * 100}%">{m}</span>
              {/each}
            </div>
            {#each bank.channels as c}
              <Meter db={c.peak_db} name={c.name} label="{kind} {c.name} {t.level}" />
            {/each}
          </div>
        {/each}
      </div>
    {:else}
      <p class="text-muted">{t.noChannels}</p>
    {/if}
  </section>
{/snippet}

<div class="grid gap-4">
  {@render group(t.inputs, t.input, audio.rx)}
  {@render group(t.outputs, t.output, audio.tx)}
</div>
