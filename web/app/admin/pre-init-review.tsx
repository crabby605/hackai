"use client"

import { useState } from "react"
import { Button } from "@/components/ui/button"
import { Card, CardContent } from "@/components/ui/card"

export type PreInitEpisode = {
  id: number; user_id: number; username: string; display_name: string | null
  project_name: string; harness: string | null; session_titles: string[]; started_at: string
  human_seconds: number; agent_seconds: number; candidate_credit_seconds: number
}

function duration(seconds: number) {
  const minutes = Math.floor(seconds / 60)
  return minutes >= 60 ? `${Math.floor(minutes / 60)}h ${minutes % 60}m` : `${minutes}m`
}

export function PreInitReview({ initialItems }: { initialItems: PreInitEpisode[] }) {
  const [items, setItems] = useState(initialItems)
  const [pending, setPending] = useState<number | null>(null)
  const [error, setError] = useState("")

  async function decide(item: PreInitEpisode, decision: "approve" | "reject") {
    setPending(item.id)
    setError("")
    try {
      const response = await fetch(`/api/v1/admin/pre-init-reviews/${item.id}/${decision}`, {
        method: "POST", credentials: "include", headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ reason: decision === "approve" ? "Reviewed the pre-initialization session evidence and approved its human-time credit." : "Reviewed the pre-initialization session evidence and excluded its time from credit." }),
      })
      if (!response.ok) throw new Error("Could not update this session. Refresh and try again.")
      setItems((current) => current.filter((entry) => entry.id !== item.id))
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : "Could not update this session.")
    } finally {
      setPending(null)
    }
  }

  return <section className="mt-10"><div className="section-heading"><div><h2>Pre-initialization time</h2><p>Older imported sessions stay uncredited until an admin approves them. Only human-time credit is restored.</p></div></div>
    {error && <p role="alert" className="mt-3 text-sm text-destructive">{error}</p>}
    {items.length ? <div className="mt-3 space-y-2">{items.map((item) => <Card key={item.id} size="sm" className="pending-review-panel"><CardContent className="flex flex-wrap items-center justify-between gap-4"><div><a className="font-medium underline" href={`/admin/users/${encodeURIComponent(item.user_id)}`}>{item.display_name ?? item.username}</a><p className="text-sm text-muted-foreground">{item.project_name} · {item.harness ?? "Unknown harness"} · {new Date(item.started_at).toLocaleString()}</p><p className="text-xs text-muted-foreground">{item.session_titles.join(" · ") || "Untitled session"} · {duration(item.human_seconds)} human · {duration(item.agent_seconds)} agent · <strong className="pending-review-label">{duration(item.candidate_credit_seconds)} held pending authenticity review</strong></p></div><div className="flex gap-2"><Button size="sm" variant="outline" disabled={pending === item.id} onClick={() => decide(item, "reject")}>{pending === item.id ? "Saving…" : "Reject time"}</Button><Button size="sm" disabled={pending === item.id} onClick={() => decide(item, "approve")}>{pending === item.id ? "Saving…" : "Approve human time"}</Button></div></CardContent></Card>)}</div> : <p className="mt-3 text-sm text-muted-foreground">No pre-initialization sessions are waiting for approval.</p>}
  </section>
}
