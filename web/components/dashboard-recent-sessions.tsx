"use client"

import { useState } from "react"
import { ChevronRight, Search, X } from "lucide-react"
import Link from "next/link"
import type { DashboardEpisode } from "@/app/lib/dashboard-usage"
import { TechnologyMark } from "@/components/technology-mark"
import { parseTimestamp } from "@/lib/local-time"
import { useHydrated } from "@/lib/use-hydrated"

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

export function DashboardRecentSessions({ episodes }: { episodes: DashboardEpisode[] }) {
  const hydrated = useHydrated()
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

  return <section className="md-card md-card-outlined md-sessions" aria-labelledby="recent-heading">
    <header className="md-card-heading md-sessions-heading">
      <div>
        <h3 id="recent-heading">Recent sessions</h3>
        <p className="md-card-sub">Your latest tracked prompts and outcomes</p>
      </div>
      <div className="md-head-actions">
        <Link className="md-text-button" href="/struggles">All sessions</Link>
        <button type="button" className="md-icon-button" aria-label={searchOpen ? "Close session search" : "Search sessions"} aria-expanded={searchOpen} onClick={() => { setSearchOpen(open => !open); if (searchOpen) setQuery("") }}>
          {searchOpen ? <X aria-hidden="true" /> : <Search aria-hidden="true" />}
        </button>
      </div>
    </header>
    <div className={`md-search${searchOpen ? " is-open" : ""}`}>
      <input type="search" value={query} onChange={event => setQuery(event.target.value)} placeholder="Filter by project or harness" aria-label="Filter recent sessions by project or harness" />
    </div>
    {!episodes.length && <p className="md-empty">No sessions yet.</p>}
    {!!episodes.length && !visibleEpisodes.length && <p className="md-empty">No recent sessions match “{query}”.</p>}
    {hydrated && grouped.map(([day, sessions]) => {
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
      return <div className="md-day" key={day}>
        <h4 className="md-day-title"><time dateTime={day}>{formatDay(day)}</time></h4>
        <div className="md-accordion-list">
          {[...projects.entries()].sort(([a], [b]) => a.localeCompare(b)).map(([project, harnesses], projectIndex) => {
            const projectSessions = [...harnesses.values()].flat().sort((a, b) => b.started_at.localeCompare(a.started_at))
            return <details className="md-accordion" key={project} open={day === latest && projectIndex === 0}>
              <summary className="md-accordion-trigger">
                <ChevronRight className="md-chevron" aria-hidden="true" />
                <span>{project}</span>
                <small>· {projectSessions.length} {projectSessions.length === 1 ? "session" : "sessions"}</small>
              </summary>
              <div className="md-accordion-panel"><div>
                {[...harnesses.entries()].sort(([a], [b]) => a.localeCompare(b)).map(([harness, items]) => <details className="md-accordion md-accordion-nested" key={harness} open>
                  <summary className="md-accordion-trigger">
                    <ChevronRight className="md-chevron" aria-hidden="true" />
                    <TechnologyMark kind="harness" value={harness} className="size-5" />
                    <span>{harness}</span>
                    <small>· {items.length}</small>
                  </summary>
                  <div className="md-accordion-panel"><div className="md-session-list">
                    {items.sort((a, b) => b.started_at.localeCompare(a.started_at)).map(session => {
                      const pending = session.pre_init_review_status === "pending"
                      return <Link key={session.id} href={`/struggles/${encodeURIComponent(session.id)}`} className="md-session-row">
                        <span className="md-session-main">
                          <b>{session.session_titles?.[0] || `Session ${session.id}`}</b>
                          <small>
                            <time dateTime={session.started_at}>{formatTime(session.started_at)}</time>
                            {pending
                              ? <> · {duration(Math.min(session.pending_review_seconds ?? 0, session.human_seconds))} awaiting admin review</>
                              : <> · {duration(Math.min(session.credited_seconds, session.human_seconds))} human time</>}
                            <> · {session.attempts} {session.attempts === 1 ? "prompt" : "prompts"}</>
                          </small>
                        </span>
                        <span className={`md-status-chip${pending ? " is-pending" : session.resolved ? " is-resolved" : ""}`}>
                          {pending ? "Pending review" : session.resolved ? "Resolved" : "Review next"}
                        </span>
                      </Link>
                    })}
                  </div></div>
                </details>)}
              </div></div>
            </details>
          })}
        </div>
      </div>
    })}
  </section>
}
