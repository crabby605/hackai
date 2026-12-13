export function parseTimestamp(value: string) {
  if (/^\d{4}-\d{2}-\d{2}$/.test(value)) return new Date(`${value}T12:00:00`)
  const normalized = value.trim().replace(" ", "T")
  // PostgreSQL's `to_char(..., 'OF')` can produce `+00`; JS expects `+00:00`.
  const hourOnlyOffset = /([+-]\d{2})$/.exec(normalized)
  const withMinutes = hourOnlyOffset ? `${normalized}:00` : normalized
  const withZone = /(?:Z|[+-]\d{2}:?\d{2})$/i.test(withMinutes) ? withMinutes : `${withMinutes}Z`
  return new Date(withZone)
}
