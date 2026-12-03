<script lang="ts">
  import type { Audio, Channel } from './api'
  import { t } from './i18n'
  import Meter from './Meter.svelte'
  import { MARKS, position } from './meterScale'

  let { audio }: { audio: Audio } = $props()
  const BANK = 8

  const banks = (list: Channel[]) =>
    Array.from({ length: Math.ceil(list.length / BANK) }, (_, b) => ({ first: b * BANK, channels: list.slice(b * BANK, b * BANK + BANK) }))
</script>

{#snippet group(title: string, kind: string, list: Channel[])}
  <section class="card">
    <h2 class="card-title">{title}</h2>
    {#if list.length}
      <div class="flex flex-wrap gap-3">
        {#each banks(list) as bank}
          <div
            class="flex gap-0.5 rounded-md bg-[#141416] px-2.5 pt-2.5 pb-2 shadow-[inset_0_0_0_1px_#26262b]"
            role="group"
            aria-label="{title} {bank.first + 1}–{bank.first + bank.channels.length}"
          >
            <!-- Same height and offsets as the meters' bars. -->
            <div class="relative mt-[24px] mb-[17px] h-48 w-6 font-mono text-[9px] text-[#8b8b94]" aria-hidden="true">
              {#each MARKS as m}
                <span class="absolute right-1 translate-y-1/2 tabular-nums" style:bottom="{position(m) * 100}%">{m === 0 ? '0' : String(m).replace('-', '−')}</span>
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
