/** A short, calm time label: "now", "5m", "3h", "Tue", "4 Mar". */
export function shortTime(ms: number | null | undefined, now = Date.now()): string {
  if (!ms) return ''
  const diff = now - ms
  if (diff < 60_000) return 'now'
  if (diff < 3_600_000) return `${Math.floor(diff / 60_000)}m`
  if (diff < 86_400_000) return `${Math.floor(diff / 3_600_000)}h`
  const d = new Date(ms)
  if (diff < 6 * 86_400_000) return d.toLocaleDateString(undefined, { weekday: 'short' })
  return d.toLocaleDateString(undefined, { day: 'numeric', month: 'short' })
}

export function fullTime(ms: number): string {
  return new Date(ms).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' })
}

/** When something in the future happens: "in 5m", "in 3h", "Tue 09:00", "4 Mar". */
export function untilTime(ms: number | null | undefined, now = Date.now()): string {
  if (!ms) return ''
  const diff = ms - now
  if (diff <= 0) return 'now'
  if (diff < 3_600_000) return `in ${Math.max(1, Math.round(diff / 60_000))}m`
  if (diff < 86_400_000) return `in ${Math.round(diff / 3_600_000)}h`
  const d = new Date(ms)
  if (diff < 6 * 86_400_000) return d.toLocaleString(undefined, { weekday: 'short', hour: '2-digit', minute: '2-digit' })
  return d.toLocaleDateString(undefined, { day: 'numeric', month: 'short' })
}
