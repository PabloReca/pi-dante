<script lang="ts">
  import type { Audio, Channel } from './api'
  import { t } from './i18n'
  import Meter from './Meter.svelte'
  import { MARKS, position } from './meterScale'

  let { audio }: { audio: Audio } = $props()
</script>

{#snippet group(title: string, kind: string, list: Channel[])}
  <section class="card">
    <h2 class="card-title">{title}</h2>
    {#if list.length}
      <!-- All channels in one row; it scrolls sideways when it does not fit, the scale stays. -->
      <div class="flex overflow-x-auto pb-1" role="group" aria-label="{title} 1–{list.length}">
        <div class="sticky left-0 z-10 shrink-0 bg-panel pr-1">
          <div class="relative mt-[24px] mb-[17px] h-48 w-7 font-mono text-[9px] text-muted" aria-hidden="true">
            {#each MARKS as m}
              <span class="absolute right-1 translate-y-1/2 tabular-nums" style:bottom="{position(m) * 100}%">{m === 0 ? '0' : String(m).replace('-', '−')}</span>
            {/each}
          </div>
        </div>
        <div class="flex gap-0.5">
          {#each list as c}
            <Meter db={c.peak_db} name={c.name} label="{kind} {c.name} {t.level}" />
          {/each}
        </div>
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
