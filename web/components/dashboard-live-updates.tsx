"use client"

import { useEffect } from "react"
import { useRouter } from "next/navigation"

/** Refresh server-rendered dashboard data after the authenticated SSE sync event. */
export function DashboardLiveUpdates({ enabled = true }: { enabled?: boolean }) {
  const router = useRouter()

  useEffect(() => {
    if (!enabled || typeof EventSource === "undefined") return
    const stream = new EventSource("/api/v1/sse")
    let refreshTimer: number | undefined
    const refresh = () => {
      window.clearTimeout(refreshTimer)
      refreshTimer = window.setTimeout(() => router.refresh(), 250)
    }
    stream.addEventListener("sync", refresh)
    stream.addEventListener("lag", refresh)
    return () => {
      window.clearTimeout(refreshTimer)
      stream.close()
    }
  }, [enabled, router])

  return null
}
