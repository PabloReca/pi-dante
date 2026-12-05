<script lang="ts">
  import { FLOOR, MARKS, position, zoneColor, zoneGradient } from './meterScale'

  let { db, name, label }: { db: number | null; name: string; label: string } = $props()

  const HOLD_MS = 1500
  const CLIP_MS = 2000
  const gradient = zoneGradient()

  // Peak hold: the highest recent level stays for a moment, then follows the signal down.
  let hold = $state<number | null>(null)
  let heldAt = 0
  let clipAt = $state(-Infinity)
  let now = $state(Date.now())
  $effect(() => {
    const t = Date.now()
    now = t
    if (db !== null && (hold === null || db >= hold || t - heldAt > HOLD_MS)) {
      hold = db
      heldAt = t
    } else if (db === null && t - heldAt > HOLD_MS) hold = null
    if (db !== null && db >= -0.5) clipAt = t
  })
  let lit = $derived(position(db) * 100)
  let holdAt = $derived(position(hold) * 100)
  let clipping = $derived(now - clipAt < CLIP_MS)
  const show = (v: number | null) => (v === null ? '−∞' : v.toFixed(v > -10 ? 1 : 0).replace('-', '−'))
</script>

<div class="flex w-8 flex-col items-center" role="meter" aria-label={label} aria-valuemin={FLOOR} aria-valuemax="0" aria-valuenow={db ?? FLOOR}>
  <span class="mb-1 font-mono text-[10px] leading-none tabular-nums" style:color={hold === null ? 'var(--muted)' : zoneColor(hold)}>{show(hold)}</span>
  <span class="mb-1 h-1.5 w-3 rounded-[1px] {clipping ? 'bg-[#ff3b3b] shadow-[0_0_6px_#ff3b3b]' : 'bg-[#f3d4d4]'}" title="clip"></span>
  <div class="relative h-48 w-3">
    <!-- Unlit segments show the zones faintly, like LEDs that are off. -->
    <div class="absolute inset-0 opacity-[0.22]" style:background={gradient}></div>
    <div class="absolute inset-0 transition-[clip-path] duration-100 ease-linear" style:background={gradient} style:clip-path="inset({100 - lit}% 0 0 0)"></div>
    <!-- Gaps between segments. -->
    <div class="absolute inset-0 bg-[repeating-linear-gradient(to_top,transparent_0_3px,var(--panel)_3px_4px)]"></div>
    {#if hold !== null}
      <div class="absolute inset-x-0 h-0.5" style:bottom="calc({holdAt}% - 1px)" style:background={zoneColor(hold)}></div>
    {/if}
    {#each MARKS as m}
      <span class="absolute -left-1 h-px w-1 bg-[#b4b4bc]" style:bottom="{position(m) * 100}%"></span>
    {/each}
  </div>
  <span class="mt-1.5 font-mono text-[11px] leading-none text-ink tabular-nums">{name}</span>
</div>
