"use client"

import { useEffect, useRef } from "react"

export function StatsCardReferral({ source }: { source: string }) {
  const counted = useRef(false)
  useEffect(() => {
    if (counted.current) return
    counted.current = true
    void fetch("/api/v1/stats-card-referrals", {
      method: "POST",
      credentials: "omit",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ source }),
      keepalive: true,
    }).catch(() => {})
  }, [source])
  return null
}
