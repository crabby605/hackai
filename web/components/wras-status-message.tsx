"use client"

import { useEffect, useState } from "react"

export function WrasStatusMessage({ status, initial }: { status: number; initial: string }) {
  const [message, setMessage] = useState(initial)

  useEffect(() => {
    const controller = new AbortController()
    const seed = typeof crypto.randomUUID === "function" ? crypto.randomUUID() : `${Date.now()}-${Math.random()}`
    void fetch(`/wras-response/${status}?seed=${encodeURIComponent(seed)}`, { cache: "no-store", signal: controller.signal })
      .then(response => response.ok ? response.json() as Promise<{ message?: unknown }> : null)
      .then(result => {
        if (typeof result?.message === "string" && result.message.length <= 1000) {
          setMessage(result.message)
        }
      })
      .catch(() => {})
    return () => controller.abort()
  }, [status])

  return <p>{message}</p>
}
