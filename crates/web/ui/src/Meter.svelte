<script lang="ts">
  import { fixed } from './format'

  let { db, label }: { db: number | null; label: string } = $props()
  const FLOOR = -60
  let level = $derived(db === null ? 0 : Math.max(0, Math.min(100, ((db - FLOOR) / -FLOOR) * 100)))
</script>

<div class="meter" role="meter" aria-label={label} aria-valuemin={FLOOR} aria-valuemax="0" aria-valuenow={db ?? FLOOR}>
  <div class="bar"><div class="fill" style:clip-path="inset(0 {100 - level}% 0 0)"></div></div>
  <span class="value">{db === null ? '−∞' : fixed(db, 0).replace('-', '−')} dB</span>
</div>

<style>
  .meter { display: flex; align-items: center; gap: 0.6rem; min-width: 9rem; }
  .bar { flex: 1; height: 0.6rem; border-radius: 2px; background: var(--well); overflow: hidden; }
  .fill { height: 100%; background: linear-gradient(90deg, var(--ok) 70%, var(--warn) 85%, var(--bad) 97%); transition: clip-path 0.2s linear; }
  .value { width: 4.2rem; text-align: right; font-variant-numeric: tabular-nums; color: var(--muted); white-space: nowrap; }
</style>
