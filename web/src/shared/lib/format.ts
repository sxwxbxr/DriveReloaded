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

const dayMonth = new Intl.DateTimeFormat('de-CH', { day: 'numeric', month: 'short' })
const dayMonthYear = new Intl.DateTimeFormat('de-CH', { day: 'numeric', month: 'short', year: 'numeric' })

/** `Heute`, `Gestern`, `Morgen` (Ablaufzeiten), `28. Nov.` oder mit Jahr, wenn es nicht das laufende ist. */
export function formatModified(unixSeconds: number, now: Date = new Date()): string {
  const date = new Date(unixSeconds * 1000)
  const startOfToday = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime() / 1000
  // Über Mitternacht von Tageswechseln mit Zeitumstellung gerechnet, nicht mit festen 24 h.
  const startOfYesterday = new Date(now.getFullYear(), now.getMonth(), now.getDate() - 1).getTime() / 1000
  const startOfTomorrow = new Date(now.getFullYear(), now.getMonth(), now.getDate() + 1).getTime() / 1000
  const startOfDayAfter = new Date(now.getFullYear(), now.getMonth(), now.getDate() + 2).getTime() / 1000
  if (unixSeconds >= startOfTomorrow && unixSeconds < startOfDayAfter) return 'Morgen'
  if (unixSeconds >= startOfToday && unixSeconds < startOfTomorrow) return 'Heute'
  if (unixSeconds >= startOfYesterday && unixSeconds < startOfToday) return 'Gestern'
  return date.getFullYear() === now.getFullYear() ? dayMonth.format(date) : dayMonthYear.format(date)
}

export function formatPercent(part: number, total: number): string {
  return total > 0 ? `${integer.format((part / total) * 100)} %` : '0 %'
}

/** `6 Tage 4 h`, `3 h 12 min`, `45 min`. */
export function formatDuration(seconds: number): string {
  const days = Math.floor(seconds / 86_400)
  const hours = Math.floor((seconds % 86_400) / 3600)
  const minutes = Math.floor((seconds % 3600) / 60)
  if (days > 0) return `${days} ${days === 1 ? 'Tag' : 'Tage'} ${hours} h`
  if (hours > 0) return `${hours} h ${minutes} min`
  return `${minutes} min`
}

const rate = new Intl.NumberFormat('de-DE', { minimumFractionDigits: 1, maximumFractionDigits: 1 })

/** Fehlerquote mit einer Nachkommastelle, `–` ohne Anfragen. */
export function formatRate(errors: number, requests: number): string {
  return requests > 0 ? `${rate.format((errors / requests) * 100)} %` : '–'
}

export function formatCount(value: number): string {
  return integer.format(value)
}

const clock = new Intl.DateTimeFormat('de-CH', { hour: '2-digit', minute: '2-digit' })

const dateTime = new Intl.DateTimeFormat('de-CH', { dateStyle: 'medium', timeStyle: 'short' })

export function formatDateTime(unixSeconds: number): string {
  return dateTime.format(new Date(unixSeconds * 1000))
}

export function formatTime(unixSeconds: number): string {
  return clock.format(new Date(unixSeconds * 1000))
}
