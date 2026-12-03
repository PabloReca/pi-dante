<script lang="ts">
  import { getLogs, type LogLine } from './api'
  import { t, lang } from './i18n'
  import type { Range } from './TimePicker.svelte'

  let { range }: { range: Range } = $props()

  const KEEP = 2000
  let lines = $state<LogLine[]>([])
  let failed = $state('')
  let level = $state<'all' | 'warn' | 'error'>('all')
  let service = $state('all')
  let search = $state('')

  // Live ranges keep asking for what is new; a fixed range is read once.
  $effect(() => {
    const r = range
    let stopped = false
    // Kept outside the state, so new lines do not start this effect again.
    let got: LogLine[] = []
    lines = []
    const load = async () => {
      const now = Date.now() / 1000
      const live = 'last' in r
      const since = live ? (got.at(-1)?.t ?? now - r.last * 60) : r.from
      try {
        const answer = await getLogs(since, live ? undefined : r.to)
        if (stopped) return
        const oldest = live ? now - r.last * 60 : r.from
        got = [...got, ...answer.lines].filter((l) => l.t >= oldest).slice(-KEEP)
        lines = got
        failed = ''
      } catch (e) {
        if (!stopped) failed = (e as Error).message
      }
      if (live && !stopped) setTimeout(load, document.hidden ? 10000 : 2000)
    }
    load()
    return () => (stopped = true)
  })

  const rank = { error: 0, warn: 1, info: 2, debug: 3, trace: 4 }
  let services = $derived([...new Set(lines.map((l) => l.service))].sort())
  let shown = $derived.by(() => {
    const q = search.trim().toLowerCase()
    const max = level === 'error' ? 0 : level === 'warn' ? 1 : 4
    return lines
      .filter((l) => rank[l.level] <= max && (service === 'all' || l.service === service) && (!q || `${l.message} ${l.target}`.toLowerCase().includes(q)))
      .reverse()
  })

  const time = new Intl.DateTimeFormat(lang, { hour: '2-digit', minute: '2-digit', second: '2-digit', fractionalSecondDigits: 3, hour12: false })
  const day = new Intl.DateTimeFormat(lang, { day: '2-digit', month: '2-digit' })
  const today = new Date().toDateString()
  const when = (s: number) => {
    const d = new Date(s * 1000)
    return d.toDateString() === today ? time.format(d) : `${day.format(d)} ${time.format(d)}`
  }
  const badge = { error: 'bg-bad text-white', warn: 'bg-warn/15 text-warn', info: 'bg-well text-muted', debug: 'bg-well text-muted', trace: 'bg-well text-muted' }
</script>

<section class="card mt-4" aria-label={t.logs}>
  <div class="mb-3 flex flex-wrap items-center gap-2">
    <h2 class="card-title m-0 mr-auto">{t.logs}</h2>
    <select class="field h-8 min-h-8 text-sm" aria-label={t.logsLevel} bind:value={level}>
      <option value="all">{t.logsAll}</option>
      <option value="warn">{t.logsWarnings}</option>
      <option value="error">{t.logsErrors}</option>
    </select>
    <select class="field h-8 min-h-8 text-sm" aria-label={t.logsService} bind:value={service}>
      <option value="all">{t.logsAll}</option>
      {#each services as s}<option value={s}>{s}</option>{/each}
    </select>
    <input class="field h-8 min-h-8 w-48 text-sm" type="search" placeholder={t.logsSearch} aria-label={t.logsSearch} bind:value={search} />
  </div>
  {#if failed}
    <p class="notice m-0 border-l-bad" role="alert">{t.logsMissing.replace('{e}', failed)}</p>
  {:else}
    <div class="h-96 overflow-auto rounded-md border border-line">
      <table class="w-full border-collapse font-mono text-xs">
        <thead class="sticky top-0 bg-panel text-left text-muted">
          <tr>
            <th class="border-b border-line px-2 py-1.5 font-normal whitespace-nowrap">{t.logsTime}</th>
            <th class="border-b border-line px-2 py-1.5 font-normal">{t.logsService}</th>
            <th class="border-b border-line px-2 py-1.5 font-normal">{t.logsLevel}</th>
            <th class="w-full border-b border-line px-2 py-1.5 font-normal">{t.logsMessage}</th>
          </tr>
        </thead>
        <tbody>
          {#each shown as l}
            <tr class="align-top odd:bg-bg/60">
              <td class="px-2 py-1 whitespace-nowrap text-muted tabular-nums">{when(l.t)}</td>
              <td class="px-2 py-1">{l.service}</td>
              <td class="px-2 py-1"><span class="rounded px-1.5 py-px text-[11px] uppercase {badge[l.level]}">{l.level}</span></td>
              <td class="px-2 py-1 [overflow-wrap:anywhere]">{l.message}{#if l.target}<span class="ml-2 text-muted">{l.target}</span>{/if}</td>
            </tr>
          {:else}
            <tr><td colspan="4" class="px-2 py-6 text-center font-sans text-muted">{t.logsNone}</td></tr>
          {/each}
        </tbody>
      </table>
    </div>
    <p class="mt-2 mb-0 text-xs text-muted">{t.logsShown.replace('{n}', String(shown.length)).replace('{total}', String(lines.length))}</p>
  {/if}
</section>
