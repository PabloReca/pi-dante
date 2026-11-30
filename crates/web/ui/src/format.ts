import { lang } from './i18n'

const number = (v: number, digits: number) =>
  v.toLocaleString(lang, { minimumFractionDigits: digits, maximumFractionDigits: digits })

export const fixed = number

export function bytes(v: number): string {
  if (v >= 2 ** 30) return `${number(v / 2 ** 30, 1)} GB`
  return `${number(v / 2 ** 20, 0)} MB`
}

export function bits(v: number): string {
  if (v >= 1e6) return `${number(v / 1e6, 1)} Mb/s`
  return `${number(v / 1e3, 0)} kb/s`
}

export function duration(s: number): string {
  const d = Math.floor(s / 86400)
  const h = Math.floor((s % 86400) / 3600)
  const m = Math.floor((s % 3600) / 60)
  if (d) return `${d} d ${h} h`
  return h ? `${h} h ${m} min` : `${m} min`
}

/** The clock service reports nanoseconds scaled by 2^32. */
export function clockTime(raw: number | null): string {
  if (raw === null) return '–'
  const ns = raw / 2 ** 32
  const abs = Math.abs(ns)
  if (abs >= 1e6) return `${number(ns / 1e6, 2)} ms`
  if (abs >= 1e3) return `${number(ns / 1e3, 1)} µs`
  return `${number(ns, 0)} ns`
}

export function identity(id: number[] | string | null): string {
  if (!id) return '–'
  if (typeof id === 'string') return id
  // PTPv1 identities are a MAC address padded with zeros.
  const short = id.length === 8 && !id[6] && !id[7] ? id.slice(0, 6) : id
  return short.map((b) => b.toString(16).padStart(2, '0')).join(':')
}
