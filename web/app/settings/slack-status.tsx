"use client"

import { useEffect, useState } from "react"
import { Button } from "@/components/ui/button"

type State = { available: boolean; connected: boolean }

export function SlackStatusSettings() {
  const [state, setState] = useState<State | null>(null)
  const [pending, setPending] = useState(false)
  const [message, setMessage] = useState("")
  async function refresh() {
    const response = await fetch("/api/v1/me/slack/status", { credentials: "include", cache: "no-store" })
    if (response.ok) setState(await response.json() as State)
  }
  useEffect(() => { void refresh() }, [])
  async function disconnect() {
    setPending(true)
    const response = await fetch("/api/v1/me/slack/disconnect", { method: "POST", credentials: "include" })
    setMessage(response.ok ? "Slack disconnected. HackAI will stop changing your status." : "Could not disconnect Slack. Please retry.")
    await refresh()
    setPending(false)
  }
  return <section className="settings-page settings-api-key">
    <div className="section-heading"><div><h2>Slack status</h2><p>With your permission, HackAI can show which project you’re working on and how long the current session has been active.</p></div></div>
    {!state ? <p className="text-sm text-muted-foreground">Loading connection…</p> : !state.available ? <p className="text-sm text-muted-foreground">Slack status connection is not configured on this server yet.</p> : state.connected ? <div className="flex flex-wrap items-center gap-3"><span className="text-sm">Connected · status refreshes after project syncs and expires after two hours.</span><Button variant="outline" disabled={pending} onClick={() => void disconnect()}>{pending ? "Disconnecting…" : "Disconnect Slack"}</Button></div> : <div className="flex flex-wrap items-center gap-3"><p className="max-w-2xl text-sm text-muted-foreground">Slack will ask you to authorize HackAI to update your personal status. Your Slack token is encrypted on the server, used only for your status, and removed when you disconnect.</p><Button render={<a href="/api/v1/me/slack/connect" />}>Connect Slack</Button></div>}
    {message && <p className="mt-3 text-sm" role="status">{message}</p>}
  </section>
}
