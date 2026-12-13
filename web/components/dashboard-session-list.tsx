"use client"

import { useState } from "react"
import type { DashboardEpisode } from "@/app/lib/dashboard-usage"
import { TechnologyMark } from "@/components/technology-mark"
import { Badge } from "@/components/ui/badge"
import { Button } from "@/components/ui/button"
import { Input } from "@/components/ui/input"
import { Search, X } from "lucide-react"
import Link from "next/link"
import { parseTimestamp } from "@/lib/local-time"

function localDayKey(value: string) {
  const date = parseTimestamp(value)
  if (Number.isNaN(date.getTime())) return "unknown"
  return [date.getFullYear(), String(date.getMonth() + 1).padStart(2, "0"), String(date.getDate()).padStart(2, "0")].join("-")
}

function formatDay(key: string) {
  if (key === "unknown") return "Date unavailable"
  const [year, month, day] = key.split("-").map(Number)
  const date = new Date(year, month - 1, day, 12)
  const options: Intl.DateTimeFormatOptions = { day: "numeric", month: "long" }
  if (year !== new Date().getFullYear()) options.year = "numeric"
  return new Intl.DateTimeFormat(undefined, options).format(date)
}

function formatTime(value: string) {
  const date = parseTimestamp(value)
  return Number.isNaN(date.getTime()) ? "" : new Intl.DateTimeFormat(undefined, { hour: "2-digit", minute: "2-digit" }).format(date)
}

function duration(seconds: number) {
  const minutes = Math.floor(Math.max(0, seconds) / 60)
  return minutes >= 60 ? `${Math.floor(minutes / 60)}h ${minutes % 60}m` : `${minutes}m`
}

export function DashboardSessionList({ episodes }: { episodes: DashboardEpisode[] }) {
  const [searchOpen, setSearchOpen] = useState(false)
  const [query, setQuery] = useState("")
  const normalizedQuery = query.trim().toLocaleLowerCase()
  const visibleEpisodes = normalizedQuery ? episodes.filter(episode => [episode.project_name, episode.harness, ...(episode.session_titles ?? [])]
    .some(value => value?.toLocaleLowerCase().includes(normalizedQuery))) : episodes
  const days = new Map<string, DashboardEpisode[]>()
  for (const episode of visibleEpisodes) {
    const key = localDayKey(episode.started_at)
    const group = days.get(key) ?? []
    group.push(episode)
    days.set(key, group)
  }
  const grouped = [...days.entries()].sort(([a], [b]) => b.localeCompare(a))
  const latest = grouped[0]?.[0]

  if (!episodes.length) return <p className="empty">No sessions yet.</p>
  return <>
    <div className="mb-3 flex items-center justify-end gap-2">
      {searchOpen && <Input type="search" value={query} onChange={event => setQuery(event.target.value)} placeholder="Search recent sessions" aria-label="Search recent sessions" className="max-w-sm" />}
      <Button variant="outline" size="icon-sm" aria-label={searchOpen ? "Close session search" : "Search sessions"} aria-expanded={searchOpen} onClick={() => { setSearchOpen(open => !open); if (searchOpen) setQuery("") }}>
        {searchOpen ? <X /> : <Search />}
      </Button>
    </div>
    {!visibleEpisodes.length && <p className="empty">No recent sessions match “{query}”.</p>}
    {grouped.map(([day, sessions]) => {
      const projects = new Map<string, Map<string, DashboardEpisode[]>>()
      for (const session of sessions) {
        const project = session.project_name?.trim() || "Unassigned project"
        const harness = session.harness?.trim() || "Other"
        const harnesses = projects.get(project) ?? new Map<string, DashboardEpisode[]>()
        const items = harnesses.get(harness) ?? []
        items.push(session)
        harnesses.set(harness, items)
        projects.set(project, harnesses)
      }
      return <section key={day} className="mt-4 space-y-2">
        <h3 className="text-sm font-semibold"><time dateTime={day}>{formatDay(day)}</time></h3>
        {[...projects.entries()].sort(([a], [b]) => a.localeCompare(b)).map(([project, harnesses]) => {
          const projectSessions = [...harnesses.values()].flat().sort((a, b) => b.started_at.localeCompare(a.started_at))
          return <details key={project} className="rounded-lg border px-3" open={day === latest}>
            <summary className="cursor-pointer py-2 text-sm"><b>{project}</b><span className="ml-2 text-muted-foreground">· {projectSessions.length} {projectSessions.length === 1 ? "session" : "sessions"}</span></summary>
            <div className="space-y-2 pb-2">{[...harnesses.entries()].sort(([a], [b]) => a.localeCompare(b)).map(([harness, items]) => <details key={harness} className="rounded-md border px-3">
              <summary className="flex cursor-pointer items-center gap-2 py-2 text-sm"><TechnologyMark kind="harness" value={harness} className="size-4"/><span>{harness}</span><span className="text-muted-foreground">· {items.length}</span></summary>
              <div className="activity-list">{items.sort((a, b) => b.started_at.localeCompare(a.started_at)).map(session => <Link key={session.id} href={`/struggles/${encodeURIComponent(session.id)}`} className="activity-row">
                <div><b>{session.session_titles?.[0] || `Session ${session.id}`}</b><span><time dateTime={session.started_at}>{formatTime(session.started_at)}</time> · {session.pre_init_review_status === "pending" ? <strong className="pending-review-label">{duration(Math.min(session.pending_review_seconds ?? 0, session.human_seconds))} awaiting admin review</strong> : <>{duration(Math.min(session.credited_seconds, session.human_seconds))} human time</>} · {session.attempts} prompts</span></div>
                <Badge variant={session.pre_init_review_status === "pending" ? "outline" : "secondary"} className={session.pre_init_review_status === "pending" ? "pending-review-badge" : ""}>{session.pre_init_review_status === "pending" ? "Pending review" : session.resolved ? "Resolved" : "Review next"}</Badge>
              </Link>)}</div>
            </details>)}</div>
          </details>
        })}
      </section>
    })}
  </>
}
