<script lang="ts" module>
  /** The last minutes, or a fixed window in unix seconds. */
  export type Range = { last: number } | { from: number; to: number }
</script>

<script lang="ts">
  import { lang, t } from './i18n'

  let { range = $bindable(), oldest, newest }: { range: Range; oldest: number; newest: number } = $props()

  const QUICK = [5, 15, 30, 60]
  let open = $state(false)
  let panel: HTMLDivElement
  let from = $state('')
  let to = $state('')
  let error = $state('')

  const clock = new Intl.DateTimeFormat(lang, { hour: '2-digit', minute: '2-digit', second: '2-digit', hour12: false })
  const last = (m: number) => (m === 60 ? t.lastHour : t.lastMinutes.replace('{n}', String(m)))
  let label = $derived('last' in range ? last(range.last) : `${clock.format(range.from * 1000)} – ${clock.format(range.to * 1000)}`)

  /** "HH:MM:SS" as seconds, on the day of `ref`, the most recent such time not after it. */
  function parse(text: string, ref: number): number | null {
    const m = /^(\d{1,2}):(\d{2})(?::(\d{2}))?$/.exec(text.trim())
    if (!m || +m[1] > 23 || +m[2] > 59 || +(m[3] ?? 0) > 59) return null
    const d = new Date(ref * 1000)
    d.setHours(+m[1], +m[2], +(m[3] ?? 0), 0)
    let s = d.getTime() / 1000
    if (s > ref + 1) s -= 86400
    return s
  }

  function show() {
    const [a, b] = 'last' in range ? [newest - range.last * 60, newest] : [range.from, range.to]
    from = clock.format(a * 1000)
    to = clock.format(b * 1000)
    error = ''
    open = !open
  }

  function apply(e: Event) {
    e.preventDefault()
    const a = parse(from, newest)
    const b = parse(to, newest)
    if (a === null || b === null) error = t.badTime
    else if (b <= a) error = t.badOrder
    else if (b < oldest) error = t.tooOld
    else {
      range = { from: Math.max(a, oldest), to: b }
      open = false
    }
  }

  function quick(m: number) {
    range = { last: m }
    open = false
  }

  $effect(() => {
    if (!open) return
    const close = (e: Event) => {
      if (e instanceof KeyboardEvent ? e.key === 'Escape' : !panel.contains(e.target as Node)) open = false
    }
    addEventListener('pointerdown', close)
    addEventListener('keydown', close)
    return () => {
      removeEventListener('pointerdown', close)
      removeEventListener('keydown', close)
    }
  })
</script>

<div class="relative flex gap-2" bind:this={panel}>
  <button class="btn" aria-haspopup="dialog" aria-expanded={open} onclick={show}>
    <svg class="size-4 fill-none stroke-current stroke-[1.4]" viewBox="0 0 16 16" aria-hidden="true"><circle cx="8" cy="8" r="6.5" /><path d="M8 4v4l3 2" /></svg>
    {label}
    <span aria-hidden="true">▾</span>
  </button>
  {#if !('last' in range)}
    <button class="btn" onclick={() => quick(15)} aria-label={t.backToLive}>⟲</button>
  {/if}
  {#if open}
    <div
      class="absolute top-full left-0 z-10 mt-1.5 grid w-max max-w-[calc(100vw-2rem)] gap-4 rounded-lg border border-line bg-panel p-4 shadow-2xl sm:grid-cols-[minmax(12rem,1fr)_auto]"
      role="dialog"
      aria-label={t.range}
    >
      <form class="grid content-start gap-2.5" onsubmit={apply}>
        <h3 class="m-0 text-sm font-semibold text-muted">{t.absolute}</h3>
        <label class="grid gap-1 text-sm text-muted">{t.from}<input class="field tabular-nums" bind:value={from} inputmode="numeric" placeholder="HH:MM:SS" /></label>
        <label class="grid gap-1 text-sm text-muted">{t.to}<input class="field tabular-nums" bind:value={to} inputmode="numeric" placeholder="HH:MM:SS" /></label>
        {#if error}<p class="m-0 text-sm text-bad" role="alert">{error}</p>{/if}
        <button class="btn btn-primary justify-center">{t.applyRange}</button>
        <p class="m-0 max-w-56 text-xs text-muted">{t.keptHour}</p>
      </form>
      <ul class="m-0 grid list-none content-start gap-0.5 border-line p-0 max-sm:border-t max-sm:pt-2 sm:border-l sm:pl-4">
        {#each QUICK as m}
          <li>
            <button class="w-full cursor-pointer rounded-md px-3 py-1.5 text-left hover:bg-well {'last' in range && range.last === m ? 'text-accent' : ''}" onclick={() => quick(m)}>{last(m)}</button>
          </li>
        {/each}
      </ul>
    </div>
  {/if}
</div>
