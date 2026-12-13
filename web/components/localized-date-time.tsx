"use client"

import { useSyncExternalStore } from "react"

type Display = "date" | "time" | "datetime"

const subscribeToTimeZone = () => () => {}

function parseTimestamp(value: string) {
  if (/^\d{4}-\d{2}-\d{2}$/.test(value)) return new Date(`${value}T12:00:00`)
  const normalized = value.trim().replace(" ", "T")
  // PostgreSQL's `to_char(..., 'OF')` emits offsets such as `+00`, while
  // JavaScript's ISO parser requires the minutes to be present (`+00:00`).
  const hourOnlyOffset = /([+-]\d{2})$/.exec(normalized)
  const withMinutes = hourOnlyOffset ? `${normalized}:00` : normalized
  const withZone = /(?:Z|[+-]\d{2}:?\d{2})$/i.test(withMinutes) ? withMinutes : `${withMinutes}Z`
  return new Date(withZone)
}

function format(value: string, display: Display, timeZone?: string) {
  const date = parseTimestamp(value)
  if (Number.isNaN(date.getTime())) return "Date unavailable"
  if (display === "time") return new Intl.DateTimeFormat(undefined, { hour: "numeric", minute: "2-digit", timeZone }).format(date)
  const yearOptions: Intl.DateTimeFormatOptions = { year: "numeric", timeZone }
  const currentYear = Number(new Intl.DateTimeFormat("en", yearOptions).format(new Date()))
  const dateOptions: Intl.DateTimeFormatOptions = { day: "numeric", month: "short", timeZone }
  const dateYear = Number(new Intl.DateTimeFormat("en", yearOptions).format(date))
  if (dateYear !== currentYear) dateOptions.year = "numeric"
  const dateText = new Intl.DateTimeFormat(undefined, dateOptions).format(date)
  if (display === "date") return dateText
  const timeText = new Intl.DateTimeFormat(undefined, { hour: "numeric", minute: "2-digit", timeZone }).format(date)
  return `${dateText} · ${timeText}`
}

export function LocalizedDateTime({ value, display = "datetime", className }: { value: string; display?: Display; className?: string }) {
  const timeZone = useSyncExternalStore(
    subscribeToTimeZone,
    () => Intl.DateTimeFormat().resolvedOptions().timeZone || "UTC",
    () => "UTC",
  )
  return <time dateTime={value} className={className} suppressHydrationWarning>
    {format(value, display, timeZone)}
  </time>
}
