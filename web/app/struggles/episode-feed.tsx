"use client"

import { useCallback, useEffect, useRef, useState } from "react"

export interface Episode {
  id: string
  started_at: string
  ended_at: string
  attempts: number
  resolved: boolean
  credited_seconds: number
  human_seconds: number
  agent_seconds: number
}

const PAGE_SIZE = 20

function duration(seconds: number) {
  const minutes = Math.floor(seconds / 60)
  return minutes >= 60 ? `${Math.floor(minutes / 60)}h ${minutes % 60}m` : `${minutes}m`
}

export function EpisodeFeed({ initialEpisodes }: { initialEpisodes: Episode[] }) {
  const [episodes, setEpisodes] = useState(initialEpisodes)
  const [hasMore, setHasMore] = useState(initialEpisodes.length === PAGE_SIZE)
  const [loading, setLoading] = useState(false)
  const [error, setError] = useState(false)
  const sentinel = useRef<HTMLDivElement>(null)
  const inFlight = useRef(false)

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
    <div className="data-list">
      {episodes.length === 0 ? <p className="empty">Recorded episodes will appear here after your next sync.</p> : episodes.map((episode) => (
        <a href={`/struggles/${encodeURIComponent(episode.id)}`} key={episode.id} className="list-item">
          <div><div className="item-title">{episode.resolved ? "Resolved" : "Unresolved"} · {episode.attempts} attempt{episode.attempts === 1 ? "" : "s"}</div><div className="item-meta">Started {episode.started_at} · ended {episode.ended_at}</div></div>
          <div><div className="item-value">{duration(episode.credited_seconds)}</div><div className="item-detail">Review →</div></div>
        </a>
      ))}
    </div>
    {hasMore && <div ref={sentinel} className="py-4 text-center text-sm text-muted-foreground" aria-live="polite">
      {loading ? "Loading older sessions…" : error ? <button className="underline" onClick={() => void loadMore()}>Could not load sessions. Try again</button> : "Scroll for older sessions"}
    </div>}
  </>
}
