"use client"

import { createContext, useContext, useSyncExternalStore } from "react"

const ReviewZone = createContext("")
const zoneChanged = "hackai-review-zone"
const zones = ["UTC", ...Intl.supportedValuesOf("timeZone")]
const subscribe = (callback: () => void) => {
  window.addEventListener(zoneChanged, callback)
  window.addEventListener("storage", callback)
  return () => {
    window.removeEventListener(zoneChanged, callback)
    window.removeEventListener("storage", callback)
  }
}

export function ReviewTimes({ accountId, children }: { accountId: string; children: React.ReactNode }) {
  const key = `hackai:review-zone:${accountId}`
  const zone = useSyncExternalStore(subscribe, () => localStorage.getItem(key) ?? "", () => "")
  return <ReviewZone.Provider value={zone}>
    <label className="my-4 flex flex-wrap items-center gap-2 text-sm">
      User time zone
      <select className="max-w-full rounded-md border bg-background px-2 py-1" value={zone} onChange={event => {
        localStorage.setItem(key, event.target.value)
        window.dispatchEvent(new Event(zoneChanged))
      }}>
        <option value="">Unknown — select if known</option>
        {zones.map(value => <option key={value}>{value}</option>)}
      </select>
    </label>
    {children}
  </ReviewZone.Provider>
}

export function ReviewTime({ value }: { value: string | number }) {
  const zone = useContext(ReviewZone)
  const adminZone = useSyncExternalStore(subscribe, () => Intl.DateTimeFormat().resolvedOptions().timeZone, () => "")
  const date = new Date(value)
  if (!Number.isFinite(date.getTime())) return <span>Time unavailable</span>

  const format = (timeZone: string) => new Intl.DateTimeFormat("en", {
    timeZone, year: "numeric", month: "short", day: "numeric",
    hour: "numeric", minute: "2-digit", second: "2-digit", timeZoneName: "short",
  }).format(date)

  return <time dateTime={date.toISOString()} className="inline-flex flex-wrap gap-x-3">
    <span>{adminZone ? "Your time" : "UTC"} {format(adminZone || "UTC")}</span>
    {zones.includes(zone) && <span>User time {format(zone)}</span>}
  </time>
}
