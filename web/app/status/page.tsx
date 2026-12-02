"use client"

import { useCallback, useEffect, useState } from "react"
import { Badge } from "@/components/ui/badge"
import { Card, CardContent } from "@/components/ui/card"

type ComponentHealth = { status: string }
type Health = {
  status: string
  version: string
  uptime_seconds: number
  components: Record<string, ComponentHealth>
}

function formatUptime(seconds: number) {
  const hours = Math.floor(seconds / 3600)
  const days = Math.floor(hours / 24)
  return days > 0 ? `${days}d ${hours % 24}h` : `${hours}h ${Math.floor((seconds % 3600) / 60)}m`
}

export default function StatusPage() {
  const [health, setHealth] = useState<Health | null>(null)
  const [latency, setLatency] = useState<number | null>(null)
  const [checkedAt, setCheckedAt] = useState<string | null>(null)
  const [failed, setFailed] = useState(false)

  const check = useCallback(async () => {
    const started = performance.now()
    try {
      const response = await fetch("/api/v1/health", { cache: "no-store" })
      const nextLatency = Math.round(performance.now() - started)
      setLatency(nextLatency)
      setFailed(!response.ok)
      if (response.ok) setHealth(await response.json() as Health)
    } catch {
      setLatency(Math.round(performance.now() - started))
      setFailed(true)
    }
    setCheckedAt(new Date().toISOString())
  }, [])

  useEffect(() => {
    void check()
    const timer = window.setInterval(() => void check(), 15_000)
    return () => window.clearInterval(timer)
  }, [check])

  const state = failed ? "degraded" : health?.status ?? "checking"
  const label = state === "operational" ? "Operational" : state === "degraded" ? "Degraded" : "Checking"

  return <main className="page-content">
    <p className="eyebrow">HackAI status</p>
    <h1>Service <em>health.</em></h1>
    <p className="muted">Live API and database checks. Historical uptime is not collected.</p>
    <Card style={{ marginTop: "2rem" }}>
      <CardContent className="flex flex-wrap items-center justify-between gap-4">
        <strong>Current service status</strong>
        <Badge variant={state === "operational" ? "default" : state === "degraded" ? "destructive" : "secondary"}>{label}</Badge>
      </CardContent>
    </Card>
    <div className="mt-6 grid gap-3 sm:grid-cols-2">
      {Object.entries(health?.components ?? {}).map(([name, component]) => <Card key={name}>
        <CardContent className="flex items-center justify-between gap-3">
          <strong className="capitalize">{name}</strong>
          <Badge variant={component.status === "operational" ? "default" : "destructive"}>{component.status}</Badge>
        </CardContent>
      </Card>)}
      {!health && <p className="empty">{failed ? "The health endpoint could not be reached." : "Checking services…"}</p>}
    </div>
    <p className="muted mt-5">
      {health && `API process uptime ${formatUptime(health.uptime_seconds)} · `}
      Browser to API {latency == null ? "round trip pending" : `${latency} ms`}
      {health && ` · API v${health.version}`}
      {checkedAt && ` · Checked ${new Date(checkedAt).toLocaleTimeString()}`}
    </p>
  </main>
}
