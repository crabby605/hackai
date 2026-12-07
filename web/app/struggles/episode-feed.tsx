"use client"

import { useCallback, useEffect, useRef, useState } from "react"
import { TechnologyMark } from "@/components/technology-mark"
import { Button } from "@/components/ui/button"
import { Input } from "@/components/ui/input"
import { Search, X } from "lucide-react"

export interface Episode {
  id: string
  session_titles?: string[]
  project_name?: string | null
  harness?: string | null
  started_at: string
  ended_at: string
  attempts: number
  resolved: boolean
  credited_seconds: number
  pre_init_review_status?: "not_applicable" | "pending" | "approved" | "rejected"
  pending_review_seconds?: number
  human_seconds: number
  agent_seconds: number
}

const PAGE_SIZE = 20

function duration(seconds: number) {
  const minutes = Math.floor(seconds / 60)
  return minutes >= 60 ? `${Math.floor(minutes / 60)}h ${minutes % 60}m` : `${minutes}m`
}

function displayDate(value: string) {
  const date = new Date(value)
  if (Number.isNaN(date.getTime())) return "Date unavailable"
  const options: Intl.DateTimeFormatOptions = { day: "numeric", month: "short" }
  if (date.getFullYear() !== new Date().getFullYear()) options.year = "numeric"
  return new Intl.DateTimeFormat(undefined, options).format(date)
}

export function EpisodeFeed({ initialEpisodes }: { initialEpisodes: Episode[] }) {
  const [episodes, setEpisodes] = useState(initialEpisodes)
  const [hasMore, setHasMore] = useState(initialEpisodes.length === PAGE_SIZE)
  const [loading, setLoading] = useState(false)
  const [error, setError] = useState(false)
  const [searchOpen, setSearchOpen] = useState(false)
  const [query, setQuery] = useState("")
  const sentinel = useRef<HTMLDivElement>(null)
  const inFlight = useRef(false)

  const normalizedQuery = query.trim().toLocaleLowerCase()
  const filteredEpisodes = normalizedQuery
    ? episodes.filter(episode => [episode.project_name, episode.harness, ...(episode.session_titles ?? []), episode.resolved ? "resolved" : "needs review"]
      .some(value => value?.toLocaleLowerCase().includes(normalizedQuery)))
    : episodes

  const loadMore = useCallback(async () => {
    if (inFlight.current || !hasMore) return
    inFlight.current = true
    setLoading(true)
    setError(false)
    try {
      const response = await fetch(`/api/v1/episodes?limit=${PAGE_SIZE}&offset=${episodes.length}`, { credentials: "include" })
      if (!response.ok) throw new Error("Could not load older sessions")
      const next = await response.json() as Episode[]
      setEpisodes((current) => [...current, ...next])
      setHasMore(next.length === PAGE_SIZE)
    } catch {
      setError(true)
    } finally {
      inFlight.current = false
      setLoading(false)
    }
  }, [episodes.length, hasMore, loading])

  const searchOlder = async () => {
    if (inFlight.current || !hasMore) return
    inFlight.current = true
    setLoading(true)
    setError(false)
    try {
      const response = await fetch(`/api/v1/episodes?limit=${PAGE_SIZE}&offset=${episodes.length}`, { credentials: "include" })
      if (!response.ok) throw new Error("Could not search older sessions")
      const next = await response.json() as Episode[]
      setEpisodes(current => [...current, ...next])
      setHasMore(next.length === PAGE_SIZE)
    } catch {
      setError(true)
    } finally {
      inFlight.current = false
      setLoading(false)
    }
  }

  useEffect(() => {
    const node = sentinel.current
    if (!node || !hasMore || error || loading) return
    const observer = new IntersectionObserver((entries) => {
      if (entries.some((entry) => entry.isIntersecting)) void loadMore()
    }, { rootMargin: "320px" })
    observer.observe(node)
    return () => observer.disconnect()
  }, [error, hasMore, loadMore, loading])

  return <>
    <div className="mb-3 flex items-center justify-end gap-2">
      {searchOpen && <Input type="search" value={query} onChange={event => setQuery(event.target.value)} placeholder="Search project, harness, session" aria-label="Search sessions" className="max-w-sm" />}
      <Button variant="outline" size="icon-sm" aria-label={searchOpen ? "Close session search" : "Search sessions"} aria-expanded={searchOpen} onClick={() => { setSearchOpen(open => !open); if (searchOpen) setQuery("") }}>
        {searchOpen ? <X /> : <Search />}
      </Button>
    </div>
    <div className="data-list">
      {episodes.length === 0 ? <p className="empty">Recorded episodes will appear here after your next sync.</p> : filteredEpisodes.length ? filteredEpisodes.map((episode) => (
        <details key={episode.id} className="list-item episode-list-item">
          <summary className="episode-list-summary">
            <div><div className="item-title">{episode.project_name || "Unassigned project"}</div><div className="item-meta">{episode.harness && <span className="session-harness"><TechnologyMark kind="harness" value={episode.harness} className="size-4"/>{episode.harness}</span>}<span>{episode.attempts} prompt{episode.attempts === 1 ? "" : "s"}</span><time dateTime={episode.started_at}>{displayDate(episode.started_at)}</time></div></div>
            <div>{episode.pre_init_review_status === "pending" ? <><div className="item-value pending-review-time">{duration(Math.min(episode.pending_review_seconds ?? 0, episode.human_seconds))}</div><div className="item-detail pending-review-label">Awaiting authenticity review</div></> : <><div className="item-value">{duration(Math.min(episode.credited_seconds, episode.human_seconds))}</div><div className="item-detail">Human time · expand</div></>}</div>
          </summary>
          <div className="episode-list-expanded"><span>{episode.session_titles?.[0] || (episode.resolved ? "Resolved session" : "Session needs review")}</span><a href={`/struggles/${encodeURIComponent(episode.id)}`}>Review session →</a></div>
        </details>
      )) : <p className="empty">No loaded sessions match “{query}”.</p>}
    </div>
    {normalizedQuery && filteredEpisodes.length === 0 && hasMore && <div className="py-3 text-center text-sm text-muted-foreground">
      <button className="underline" onClick={() => void searchOlder()} disabled={loading}>{loading ? "Searching older sessions…" : "Search older sessions"}</button>
    </div>}
    {hasMore && <div ref={sentinel} className="py-4 text-center text-sm text-muted-foreground" aria-live="polite">
      {loading ? "Loading older sessions…" : error ? <button className="underline" onClick={() => void loadMore()}>Could not load sessions. Try again</button> : "Scroll for older sessions"}
    </div>}
  </>
}
