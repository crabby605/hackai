"use client"

import { ReviewTime } from "../../review-time"
import { useMemo, useState } from "react"

type Event = { event_id: string; occurred_at: string; event_kind: string; session_id_hash: string }

const humanize = (value: string) => value.replaceAll("_", " ").replace(/\b\w/g, letter => letter.toUpperCase())

export function EvidenceTimeline({ events }: { events: Event[] }) {
  const [visible, setVisible] = useState(40)
  const [selected, setSelected] = useState<string | null>(null)
  const summary = useMemo(() => {
    const kinds = new Map<string, number>()
    const sessions = new Map<string, Event[]>()
    for (const event of events) {
      kinds.set(event.event_kind, (kinds.get(event.event_kind) ?? 0) + 1)
      const rows = sessions.get(event.session_id_hash) ?? []
      rows.push(event)
      sessions.set(event.session_id_hash, rows)
    }
    return {
      kinds: [...kinds.entries()].sort((a, b) => b[1] - a[1]),
      sessions: [...sessions.values()].sort((a, b) => b.length - a.length),
    }
  }, [events])
  const max = Math.max(1, ...summary.kinds.map(([, count]) => count))

  return <div className="space-y-5">
    <div className="grid gap-3 sm:grid-cols-3">
      <article className="rounded-xl border bg-card p-4"><p className="item-meta">Recorded events</p><strong className="text-2xl">{events.length.toLocaleString()}</strong></article>
      <article className="rounded-xl border bg-card p-4"><p className="item-meta">Session groups</p><strong className="text-2xl">{summary.sessions.length.toLocaleString()}</strong></article>
      <article className="rounded-xl border bg-card p-4"><p className="item-meta">Event types</p><strong className="text-2xl">{summary.kinds.length.toLocaleString()}</strong></article>
    </div>

    <section className="rounded-xl border bg-card p-4">
      <h2 className="font-semibold">Event mix</h2>
      <div className="mt-4 space-y-3">
        {summary.kinds.map(([kind, count]) => <div key={kind} className="grid grid-cols-[minmax(100px,180px)_1fr_3rem] items-center gap-3 text-sm">
          <span className="truncate">{humanize(kind)}</span>
          <div className="h-2 overflow-hidden rounded-full bg-muted"><div className="h-full rounded-full bg-primary" style={{ width: `${Math.max(2, count / max * 100)}%` }} /></div>
          <span className="text-right tabular-nums text-muted-foreground">{count}</span>
        </div>)}
      </div>
    </section>

    <section className="space-y-2">
      <h2 className="font-semibold">Session timeline</h2>
      {summary.sessions.map((session, index) => {
        const key = session[0]?.session_id_hash ?? String(index)
        const open = selected === key
        return <article key={key} className="overflow-hidden rounded-xl border bg-card">
          <button className="flex w-full min-w-0 flex-wrap items-center justify-between gap-3 p-4 text-left hover:bg-muted/50" onClick={() => setSelected(open ? null : key)} aria-expanded={open}>
            <span className="min-w-0"><strong>Session {index + 1}</strong><span className="ml-3 text-sm text-muted-foreground">{session.length} events · <ReviewTime value={session[0].occurred_at} /> to <ReviewTime value={session[session.length - 1].occurred_at} /></span></span>
            <span className="shrink-0 text-sm text-muted-foreground">{open ? "Hide timeline" : "View timeline"}</span>
          </button>
          {open && <ol className="max-h-96 divide-y overflow-y-auto border-t px-4">
            {session.slice(0, visible).map(event => <li className="flex flex-wrap items-center justify-between gap-2 py-3 text-sm" key={event.event_id}>
              <span className="font-medium">{humanize(event.event_kind)}</span><span className="text-muted-foreground"><ReviewTime value={event.occurred_at} /></span>
            </li>)}
            {session.length > visible && <li className="py-3"><button className="text-sm font-medium underline" onClick={() => setVisible(n => n + 40)}>Show 40 more events</button></li>}
          </ol>}
        </article>
      })}
    </section>
  </div>
}
