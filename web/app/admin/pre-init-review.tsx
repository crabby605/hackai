"use client"

import { useMemo, useState } from "react"
import { Button } from "@/components/ui/button"
import { Card, CardContent } from "@/components/ui/card"
import { Input } from "@/components/ui/input"
import { LocalizedDateTime } from "@/components/localized-date-time"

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
  const [query, setQuery] = useState("")
  const [page, setPage] = useState(0)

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

  const groups = useMemo(() => {
    const grouped = new Map<string, { owner: PreInitEpisode; items: PreInitEpisode[]; held: number; latest: number }>()
    for (const item of items) {
      const key = `${item.user_id}\u0000${item.project_name}\u0000${item.harness ?? "Unknown harness"}`
      const group = grouped.get(key) ?? { owner: item, items: [], held: 0, latest: 0 }
      group.items.push(item)
      group.held += item.candidate_credit_seconds
      group.latest = Math.max(group.latest, Date.parse(item.started_at) || 0)
      grouped.set(key, group)
    }
    const normalizedQuery = query.trim().toLocaleLowerCase()
    return [...grouped.values()]
      .filter(group => !normalizedQuery || [group.owner.username, group.owner.display_name, group.owner.project_name, group.owner.harness, ...group.items.flatMap(item => item.session_titles)].join(" ").toLocaleLowerCase().includes(normalizedQuery))
      .sort((left, right) => right.latest - left.latest)
  }, [items, query])
  const pageSize = 10
  const pageCount = Math.max(1, Math.ceil(groups.length / pageSize))
  const currentPage = Math.min(page, pageCount - 1)
  const visibleGroups = groups.slice(currentPage * pageSize, (currentPage + 1) * pageSize)
  const totalHeld = items.reduce((sum, item) => sum + item.candidate_credit_seconds, 0)

  return <section className="mt-10"><div className="section-heading"><div><h2>Imported time · needs review</h2><p>Older imported sessions are held out of credited time until approved. Approval restores human time only.</p></div>{items.length > 0 && <div className="text-right"><strong className="text-lg tabular-nums">{duration(totalHeld)}</strong><p className="text-xs text-muted-foreground">held across {items.length} sessions</p></div>}</div>
    {error && <p role="alert" className="mt-3 text-sm text-destructive">{error}</p>}
    {items.length ? <>
      <div className="mt-4 flex flex-wrap items-center justify-between gap-3"><Input aria-label="Search imported sessions" placeholder="Search account, project, harness, or session" value={query} onChange={event => { setQuery(event.target.value); setPage(0) }} className="max-w-sm" /><span className="text-sm text-muted-foreground">{groups.length} project and harness groups</span></div>
      {visibleGroups.length ? <div className="mt-3 space-y-2">{visibleGroups.map(group => <details key={`${group.owner.user_id}-${group.owner.project_name}-${group.owner.harness ?? "other"}`} className="rounded-xl border bg-card">
        <summary className="flex cursor-pointer list-none flex-wrap items-center justify-between gap-3 px-4 py-3 [&::-webkit-details-marker]:hidden"><span className="min-w-0"><a className="font-medium underline" href={`/admin/users/${encodeURIComponent(group.owner.user_id)}`} onClick={event => event.stopPropagation()}>{group.owner.display_name ?? group.owner.username}</a><span className="text-muted-foreground"> · {group.owner.project_name} · {group.owner.harness ?? "Unknown harness"}</span></span><span className="flex shrink-0 items-center gap-3 text-sm"><span>{group.items.length} {group.items.length === 1 ? "session" : "sessions"}</span><strong className="pending-review-label tabular-nums">{duration(group.held)} held</strong></span></summary>
        <div className="divide-y border-t">{group.items.sort((a, b) => Date.parse(b.started_at) - Date.parse(a.started_at)).map(item => <div key={item.id} className="flex flex-wrap items-center justify-between gap-3 px-4 py-3">
          <div className="min-w-0"><p className="font-medium">{item.session_titles.join(" · ") || "Untitled session"}</p><p className="text-xs text-muted-foreground"><LocalizedDateTime value={item.started_at} /> · {duration(item.human_seconds)} human · {duration(item.agent_seconds)} agent</p><p className="text-xs pending-review-label">Imported · {duration(item.candidate_credit_seconds)} awaits review</p></div>
          <div className="flex gap-2"><Button size="sm" variant="outline" disabled={pending === item.id} onClick={() => decide(item, "reject")}>{pending === item.id ? "Saving…" : "Reject"}</Button><Button size="sm" disabled={pending === item.id} onClick={() => decide(item, "approve")}>{pending === item.id ? "Saving…" : "Approve human time"}</Button></div>
        </div>)}</div>
      </details>)}</div> : <p className="mt-3 text-sm text-muted-foreground">No imported sessions match “{query}”.</p>}
      <div className="mt-3 flex items-center justify-between text-sm"><span className="text-muted-foreground">Page {currentPage + 1} of {pageCount}</span><div className="flex gap-2"><Button size="sm" variant="outline" disabled={currentPage === 0} onClick={() => setPage(value => Math.max(0, value - 1))}>Previous</Button><Button size="sm" variant="outline" disabled={currentPage + 1 >= pageCount} onClick={() => setPage(value => Math.min(pageCount - 1, value + 1))}>Next</Button></div></div>
    </> : <p className="mt-3 text-sm text-muted-foreground">No imported sessions are waiting for approval.</p>}
  </section>
}
