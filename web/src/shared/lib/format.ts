const UNITS = ['Byte', 'KB', 'MB', 'GB', 'TB'] as const
const decimal = new Intl.NumberFormat('de-DE', { maximumFractionDigits: 1 })
const integer = new Intl.NumberFormat('de-DE', { maximumFractionDigits: 0 })

/** `1,2 MB`, `840 KB`, `2,5 TB`. Basis 1024 wie im Dateimanager. */
export function formatBytes(bytes: number): string {
  let value = bytes
  let unit = 0
  while (value >= 1024 && unit < UNITS.length - 1) {
    value /= 1024
    unit++
  }
  const formatter = unit === 0 || value >= 100 ? integer : decimal
  return `${formatter.format(value)} ${UNITS[unit]}`
}

const SECONDS_PER_DAY = 24 * 60 * 60
const dayMonth = new Intl.DateTimeFormat('de-CH', { day: 'numeric', month: 'short' })
const dayMonthYear = new Intl.DateTimeFormat('de-CH', { day: 'numeric', month: 'short', year: 'numeric' })

/** `Heute`, `Gestern`, `28. Nov.` oder mit Jahr, wenn es nicht das laufende ist. */
export function formatModified(unixSeconds: number, now: Date = new Date()): string {
  const date = new Date(unixSeconds * 1000)
  const startOfToday = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime() / 1000
  if (unixSeconds >= startOfToday) return 'Heute'
  if (unixSeconds >= startOfToday - SECONDS_PER_DAY) return 'Gestern'
  return date.getFullYear() === now.getFullYear() ? dayMonth.format(date) : dayMonthYear.format(date)
}

export function formatPercent(part: number, total: number): string {
  return total > 0 ? `${integer.format((part / total) * 100)} %` : '0 %'
}
