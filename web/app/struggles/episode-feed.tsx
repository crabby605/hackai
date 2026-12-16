"use client"

import { useEffect, useState } from "react"
import { TechnologyMark } from "@/components/technology-mark"
import { Button } from "@/components/ui/button"
import { Input } from "@/components/ui/input"
import { LocalizedDateTime } from "@/components/localized-date-time"
import { useHydrated } from "@/lib/use-hydrated"
import { TablePagination } from "@/components/table-pagination"
import { hasNextEpisodePage } from "@/app/lib/dashboard-data.mjs"

export interface Episode {
  id: string
  session_group?: string | null
  session_titles?: string[]
  project_name?: string | null
  harness?: string | null
  started_at: string
  ended_at: string
  attempts: number
  pesdo_score_permille?: number | null
  resolved: boolean
  credited_seconds: number
  pre_init_review_status?: "not_applicable" | "pending" | "approved" | "rejected"
  pending_review_seconds?: number
  human_seconds: number
  agent_seconds: number
}

const PAGE_SIZE = 10

function duration(seconds: number) {
  if (seconds < 60) return `${seconds}s`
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

function BlockFeedback({ id }: { id: string }) {
  const [notes, setNotes] = useState<string[] | null>(null)
  const [status, setStatus] = useState<"idle" | "loading" | "error">("idle")

  async function load() {
    if (notes || status === "loading") return
    setStatus("loading")
    try {
      const response = await fetch(`/api/v1/episodes/${encodeURIComponent(id)}/improvement`, { credentials: "include" })
      if (!response.ok) throw new Error("Feedback unavailable")
      const data: { turns: { annotations?: { kind: string; note: string | null }[] }[] } = await response.json()
      setNotes([...new Set(data.turns.flatMap(turn => (turn.annotations ?? [])
        .flatMap(annotation => annotation.kind === "feedback" && annotation.note ? [annotation.note] : [])))])
      setStatus("idle")
    } catch {
      setStatus("error")
    }
  }

  return <details className="mt-2 text-sm" onToggle={event => { if (event.currentTarget.open) void load() }}>
    <summary className="cursor-pointer text-muted-foreground">Agent feedback</summary>
    {status === "loading" && <p role="status">Loading feedback…</p>}
    {status === "error" && <button type="button" className="underline" onClick={() => void load()}>Retry loading feedback</button>}
    {notes && (notes.length ? <ul className="mt-2 space-y-2">{notes.map(note => <li key={note} className="rounded-md bg-muted p-3">{note}</li>)}</ul> : <p>No feedback recorded for this block.</p>)}
  </details>
}

function SessionTimeline({ segments }: { segments: Episode[] }) {
  const hydrated = useHydrated()
  const ordered = [...segments].sort((a, b) => Date.parse(a.started_at) - Date.parse(b.started_at))
  const timeline = ordered.reduce<{ previousEnd: number; items: Array<{ part: Episode; start: number; end: number; gap: number }> }>((state, part) => {
    const start = Date.parse(part.started_at)
    const end = Date.parse(part.ended_at)
    const gap = Math.floor((start - state.previousEnd) / 1000)
    return {
      previousEnd: Number.isFinite(end) ? Math.max(state.previousEnd, end) : state.previousEnd,
      items: state.items.concat({ part, start, end, gap }),
    }
  }, { previousEnd: Number.NEGATIVE_INFINITY, items: [] }).items
  const localTime = (value: string) => new Intl.DateTimeFormat(undefined, { hour: "numeric", minute: "2-digit" }).format(new Date(value))

  if (!hydrated) return null
  return <ol aria-label="Session activity timeline" className="mt-4 space-y-3 border-l pl-4">
    {timeline.flatMap(({ part, start, end, gap }, index) => {
      const credited = Math.min(part.credited_seconds, part.human_seconds)
      const awaitingReview = part.pre_init_review_status === "pending"
      const block = <li key={part.id} className="relative rounded-lg border p-3 before:absolute before:-left-[1.35rem] before:top-4 before:size-2 before:rounded-full before:bg-emerald-500">
        <div className="flex flex-wrap items-start justify-between gap-2">
          <div>
            <p className="font-medium">{part.human_seconds > 0 || part.attempts > 0 ? "Working" : part.agent_seconds > 0 ? "Agent running" : "Recorded activity"}</p>
            <p className="item-meta">{Number.isFinite(start) && <time dateTime={part.started_at}>{displayDate(part.started_at)} · {localTime(part.started_at)}</time>}{Number.isFinite(end) && <> → <time dateTime={part.ended_at}>{Number.isFinite(start) && new Date(start).toDateString() !== new Date(end).toDateString() && `${displayDate(part.ended_at)} · `}{localTime(part.ended_at)}</time></>}</p>
          </div>
          <a className="text-sm underline" href={`/struggles/${encodeURIComponent(part.id)}`}>Review activity</a>
        </div>
        <p className="mt-2 text-sm">{duration(credited)} credited human time{part.agent_seconds > 0 && ` · ${duration(part.agent_seconds)} estimated agent runtime`}</p>
        {awaitingReview && <p className="pending-review-label">{duration(Math.min(part.pending_review_seconds ?? 0, part.human_seconds))} awaiting review</p>}
        <BlockFeedback id={part.id} />
      </li>
      return index > 0 && Number.isFinite(gap) && gap > 0
        ? [<li key={`gap-${part.id}`} className="relative py-1 text-sm text-muted-foreground before:absolute before:-left-[1.28rem] before:top-2 before:size-2 before:rounded-full before:border before:bg-background">Gap · {duration(gap)} · no credit</li>, block]
        : [block]
    })}
  </ol>
}

export function EpisodeFeed({ initialEpisodes, demo = false }: { initialEpisodes: Episode[]; demo?: boolean }) {
  const [episodes, setEpisodes] = useState(initialEpisodes)
  const [page, setPage] = useState(0)
  const [size, setSize] = useState(PAGE_SIZE)
  const [query, setQuery] = useState("")
  const [loading, setLoading] = useState(false)
  const [error, setError] = useState(false)
  const [retry, setRetry] = useState(0)

  useEffect(() => {
    if (demo || (!query.trim() && page === 0 && size === PAGE_SIZE && !retry)) {
      setEpisodes(initialEpisodes)
      setLoading(false)
      setError(false)
      return
    }
    const controller = new AbortController()
    const params = new URLSearchParams({
      grouped: "true", limit: String(size + 1), offset: String(page * size), q: query.trim(),
    })
    setLoading(true)
    setError(false)
    const timer = window.setTimeout(async () => {
      try {
        const response = await fetch(`/api/v1/episodes?${params}`, { credentials: "include", signal: controller.signal })
        if (!response.ok) throw new Error("Could not load sessions")
        const next: Episode[] = await response.json()
        if (!controller.signal.aborted) setEpisodes(next)
      } catch {
        if (!controller.signal.aborted) setError(true)
      } finally {
        if (!controller.signal.aborted) setLoading(false)
      }
    }, 200)
    return () => {
      window.clearTimeout(timer)
      controller.abort()
    }
  }, [demo, initialEpisodes, page, query, retry, size])

  const groups = new Map<string, Episode[]>()
  for (const episode of episodes) {
    const key = episode.session_group ?? episode.id
    const segments = groups.get(key) ?? []
    segments.push(episode)
    groups.set(key, segments)
  }
  const needle = query.trim().toLocaleLowerCase()
  const sessions = [...groups.entries()].filter(([, segments]) => !demo || !needle
    || segments.some(episode => [episode.project_name, episode.harness, ...(episode.session_titles ?? [])]
      .some(value => value?.toLocaleLowerCase().includes(needle))))
  const visible = demo ? sessions.slice(page * size, (page + 1) * size) : sessions.slice(0, size)

  return <>
    <div className="mb-3 flex items-center justify-end">
      <Input type="search" maxLength={120} value={query} onChange={event => { setPage(0); setQuery(event.target.value) }}
        placeholder="Search project, harness, or session" aria-label="Search sessions" className="max-w-sm" />
    </div>
    <div className="data-list" aria-busy={loading}>
      {loading ? <p className="empty" role="status">Loading sessions…</p> : error ? <p className="empty">Couldn’t load sessions. <Button variant="link" onClick={() => setRetry(value => value + 1)}>Try again</Button></p> : visible.length ? visible.map(([key, segments]) => {
        const episode = segments[0]
        const attempts = segments.reduce((sum, part) => sum + part.attempts, 0)
        const scored = segments.filter(part => part.pesdo_score_permille != null
          && (part.pesdo_score_permille !== 0 || part.attempts > 0 || part.human_seconds > 0))
        const scoreWeight = scored.reduce((sum, part) => sum + Math.max(part.attempts, 1), 0)
        const score = scoreWeight > 0
          ? scored.reduce((sum, part) => sum + (part.pesdo_score_permille ?? 0) * Math.max(part.attempts, 1), 0) / scoreWeight
          : null
        const credited = segments.reduce((sum, part) => sum + Math.min(part.credited_seconds, part.human_seconds), 0)
        const pending = segments.reduce((sum, part) => sum + (part.pre_init_review_status === "pending" ? Math.min(part.pending_review_seconds ?? 0, part.human_seconds) : 0), 0)
        return (
        <details key={key} className="list-item episode-list-item">
          <summary className="episode-list-summary">
            <div><div className="item-title">{episode.project_name || "Unassigned project"}</div><div className="item-meta">{episode.harness && <span className="session-harness"><TechnologyMark kind="harness" value={episode.harness} className="size-4"/>{episode.harness}</span>}<span>{attempts} prompt{attempts === 1 ? "" : "s"}</span><LocalizedDateTime value={episode.started_at} display="date" /></div></div>
            <div><div className="item-value">{duration(credited)}</div><div className="item-detail">Credited human time</div><div className="mt-1 text-xs text-muted-foreground">Activity timeline · {segments.length} {segments.length === 1 ? "block" : "blocks"}</div>{pending > 0 && <div className="pending-review-label">{duration(pending)} awaiting review</div>}</div>
          </summary>
          <div className="space-y-2 px-4 pb-4">
            {score !== null && <p className="item-meta">Hacker Score · {(score / 10).toFixed(1)}% for loaded activity</p>}
            {segments.find(part => part.session_titles?.[0])?.session_titles?.[0]}
            <SessionTimeline segments={segments} />
          </div>
        </details>
      )}) : <p className="empty">{needle ? "No sessions match your search." : "No sessions on this page."}</p>}
    </div>
    <TablePagination page={page} size={size} total={demo ? sessions.length : undefined} hasNext={hasNextEpisodePage(episodes, size)}
      disabled={loading || error} onPage={setPage} onSize={value => { setPage(0); setSize(value) }} />
  </>
}
