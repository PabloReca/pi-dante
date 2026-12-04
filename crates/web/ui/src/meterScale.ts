// Meter scale after IEC 60268-18: more resolution near full scale, where levels are set.

export const FLOOR = -60
/** Marks drawn on every meter. */
export const MARKS = [0, -3, -6, -10, -15, -20, -30, -40, -50, -60]

/** Height share (0 at the floor, 1 at 0 dBFS) of a level in dBFS. */
export function position(db: number | null): number {
  if (db === null || db <= FLOOR) return 0
  if (db >= 0) return 1
  if (db >= -20) return 0.5 + (db + 20) * 0.025 // top half: 0 to -20
  if (db >= -40) return 0.2 + (db + 40) * 0.015 // next 30 %: -20 to -40
  return (db - FLOOR) * 0.01 // last 20 %: -40 to -60
}

/** Colour zones, as on console meters: signal, nominal, hot, clip. */
const ZONES = [
  { from: FLOOR, color: '#2fbf5b' },
  { from: -18, color: '#e3c02b' },
  { from: -6, color: '#f08a24' },
  { from: -3, color: '#ec2f2f' },
]

/** Colour of a level; levels below the floor (noise at -100 dBFS, say) take the lowest zone's. */
export const zoneColor = (db: number) => ([...ZONES].reverse().find((z) => db >= z.from) ?? ZONES[0]).color

/** Vertical gradient with hard edges at the zone limits, bottom to top. */
export const zoneGradient = () =>
  'linear-gradient(to top, ' +
  ZONES.map((z, i) => {
    const a = position(z.from) * 100
    const b = (i + 1 < ZONES.length ? position(ZONES[i + 1].from) : 1) * 100
    return `${z.color} ${a}%, ${z.color} ${b}%`
  }).join(', ') +
  ')'
