"use client"

import { useEffect } from "react"
import { useRouter } from "next/navigation"

export const DASHBOARD_SYNC_EVENT = "hackai:dashboard-sync"

/** Refresh dashboard data after the authenticated SSE sync event. */
export function DashboardLiveUpdates({ enabled = true }: { enabled?: boolean }) {
  const router = useRouter()

  useEffect(() => {
    if (!enabled || typeof EventSource === "undefined") return
    const stream = new EventSource("/api/v1/sse")
    let refreshTimer: number | undefined
    let connected = false
    const refresh = () => {
      window.clearTimeout(refreshTimer)
      refreshTimer = window.setTimeout(() => {
        window.dispatchEvent(new Event(DASHBOARD_SYNC_EVENT))
        router.refresh()
      }, 250)
    }
    stream.addEventListener("open", () => {
      if (connected) refresh()
      connected = true
    })
    stream.addEventListener("sync", refresh)
    stream.addEventListener("lag", refresh)
    return () => {
      window.clearTimeout(refreshTimer)
      stream.close()
    }
  }, [enabled, router])

  return null
}
