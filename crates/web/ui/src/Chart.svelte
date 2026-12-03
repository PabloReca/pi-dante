<script lang="ts">
  import uPlot from 'uplot'
  import 'uplot/dist/uPlot.min.css'
  import { lang } from './i18n'

  interface Line {
    label: string
    color: string
    /** Draw as bars, for events: side by side, and the header adds them up. */
    bars?: -1 | 1
  }

  let {
    title,
    t,
    lines,
    values,
    format,
    min,
    max,
    integer = false,
    soft,
    onzoom,
  }: {
    title: string
    t: number[]
    lines: Line[]
    values: (number | null)[][]
    format: (v: number) => string
    min?: number
    max?: number
    /** The axis covers at least this span, and grows past it with the data. */
    soft?: [number, number]
    /** Whole numbers only, for counters. */
    integer?: boolean
    /** Called with the time span dragged over, in unix seconds. */
    onzoom?: (from: number, to: number) => void
  } = $props()

  let box: HTMLDivElement
  let plot: uPlot | null = null
  // Measured before the first drawing, so the chart never jumps from a guessed width.
  let width = $state(0)
  const HEIGHT = 160

  const time = new Intl.DateTimeFormat(lang, { hour: '2-digit', minute: '2-digit', hour12: false })
  const css = (name: string) => getComputedStyle(document.documentElement).getPropertyValue(name).trim()
  const last = (v: (number | null)[]) => {
    for (let i = v.length - 1; i >= 0; i--) if (v[i] !== null) return v[i]
    return null
  }

  function options(): uPlot.Options {
    const grid = { stroke: css('--line'), width: 1 }
    const axis = { stroke: css('--muted'), grid, ticks: { show: false }, font: '11px system-ui' }
    return {
      width,
      height: HEIGHT,
      legend: { show: false },
      cursor: { sync: { key: 'pi-dante' }, points: { size: 6 }, drag: { x: true, y: false, setScale: false } },
      hooks: {
        setSelect: [
          (u) => {
            const s = u.select
            if (s.width > 4 && onzoom) onzoom(u.posToVal(s.left, 'x'), u.posToVal(s.left + s.width, 'x'))
            u.setSelect({ left: 0, top: 0, width: 0, height: 0 }, false)
          },
        ],
      },
      scales: {
        x: { time: true },
        y: {
          range: (_u, lo, hi) => {
            const pad = (hi - lo) * 0.1 || 1
            let [a, b] = [min ?? lo - pad, max ?? hi + pad]
            if (soft) [a, b] = [Math.min(a, soft[0]), Math.max(b, soft[1])]
            return [a, b]
          },
        },
      },
      axes: [
        { ...axis, values: (_u, ticks) => ticks.map((s) => time.format(new Date(s * 1000))) },
        { ...axis, size: 64, incrs: integer ? [1, 2, 5, 10, 20, 50, 100] : undefined, values: (_u, ticks) => ticks.map(format) },
      ],
      series: [
        {},
        ...lines.map((l) => ({
          label: l.label,
          stroke: l.color,
          width: 1.5,
          paths: l.bars ? uPlot.paths.bars!({ size: [0.4, 12], align: l.bars }) : undefined,
          fill: l.bars ? l.color : lines.length === 1 ? l.color + '22' : undefined,
          points: l.bars ? { show: false } : undefined,
          spanGaps: false,
        })),
      ],
    }
  }

  $effect(() => {
    const data = [t, ...values] as uPlot.AlignedData
    // The number of lines is only known with the first data: draw again when it changes.
    if (plot && plot.series.length !== lines.length + 1) {
      plot.destroy()
      plot = null
    }
    // Hidden (another tab): wait until there is a width.
    if (!plot && width > 0) plot = new uPlot(options(), data, box)
    else plot?.setData(data)
  })

  $effect(() => {
    if (width > 0) plot?.setSize({ width, height: HEIGHT })
  })

  $effect(() => () => {
    plot?.destroy()
    plot = null
  })
</script>

<figure class="m-0 min-w-0 rounded-lg border border-line bg-panel px-2.5 pt-2.5 pb-1" aria-label={title}>
  <!-- Same height with one line or several, so the plots line up. -->
  <figcaption class="mx-1 mb-1 flex min-h-9 flex-wrap items-start justify-between gap-2 text-sm text-muted">
    <span>{title}</span>
    <span class="flex gap-4 text-right">
      {#each lines as l, i}
        {@const v = l.bars ? (values[i] ?? []).reduce<number>((sum, x) => sum + (x ?? 0), 0) : last(values[i] ?? [])}
        <span class="flex flex-col leading-tight">
          {#if lines.length > 1}<span class="text-[11px]">{l.label} </span>{/if}
          <b class="font-semibold tabular-nums" style:color={l.color}>{v === null ? '–' : format(v)}</b>
        </span>
      {/each}
    </span>
  </figcaption>
  <div class="h-40 w-full overflow-hidden" bind:this={box} bind:clientWidth={width}></div>
</figure>
