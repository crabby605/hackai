"use client"

import { useEffect, useState } from "react"

type Display = "date" | "time" | "datetime"

function parseTimestamp(value: string) {
  if (/^\d{4}-\d{2}-\d{2}$/.test(value)) return new Date(`${value}T12:00:00`)
  const withZone = /(?:Z|[+-]\d{2}:?\d{2})$/i.test(value) ? value : `${value.replace(" ", "T")}Z`
  return new Date(withZone)
}

function format(value: string, display: Display, timeZone?: string) {
  const date = parseTimestamp(value)
  if (Number.isNaN(date.getTime())) return "Date unavailable"
  if (display === "time") return new Intl.DateTimeFormat(undefined, { hour: "numeric", minute: "2-digit", timeZone }).format(date)
  const currentYear = new Date().getFullYear()
  const dateOptions: Intl.DateTimeFormatOptions = { day: "numeric", month: "short", timeZone }
  if (date.getFullYear() !== currentYear) dateOptions.year = "numeric"
  const dateText = new Intl.DateTimeFormat(undefined, dateOptions).format(date)
  if (display === "date") return dateText
  const timeText = new Intl.DateTimeFormat(undefined, { hour: "numeric", minute: "2-digit", timeZone }).format(date)
  return `${dateText} · ${timeText}`
}

export function LocalizedDateTime({ value, display = "datetime", className }: { value: string; display?: Display; className?: string }) {
  const [ready, setReady] = useState(false)
  useEffect(() => setReady(true), [])
  return <time dateTime={value} className={className} suppressHydrationWarning>
    {ready ? format(value, display) : format(value, display, "UTC")}
  </time>
}
