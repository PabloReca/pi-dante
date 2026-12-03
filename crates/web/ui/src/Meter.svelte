<script lang="ts">
  import { fixed } from './format'

  let { db, name, label }: { db: number | null; name: string; label: string } = $props()
  const FLOOR = -60
  let level = $derived(db === null ? 0 : Math.max(0, Math.min(100, ((db - FLOOR) / -FLOOR) * 100)))
</script>

<div class="flex w-7 flex-col items-center gap-1" role="meter" aria-label={label} aria-valuemin={FLOOR} aria-valuemax="0" aria-valuenow={db ?? FLOOR}>
  <span class="text-[10px] text-muted tabular-nums">{db === null ? '−∞' : fixed(db, 0).replace('-', '−')}</span>
  <div class="relative h-40 w-3 overflow-hidden rounded-sm bg-well">
    <div
      class="absolute inset-0 bg-linear-to-t from-ok from-78% via-warn via-90% to-bad transition-[clip-path] duration-200 ease-linear"
      style:clip-path="inset({100 - level}% 0 0 0)"
    ></div>
  </div>
  <span class="text-xs tabular-nums">{name}</span>
</div>
