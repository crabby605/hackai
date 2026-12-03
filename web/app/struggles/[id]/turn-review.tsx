"use client"

import { useState } from "react"
import { Button } from "@/components/ui/button"
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card"

export type ReviewTurn = {
  turn: number
  user_summary: string
  agent_summary: string
  impact: string
  next_step: string
}

const PAGE_SIZE = 20

export function TurnReview({ turns }: { turns: ReviewTurn[] }) {
  const [selected, setSelected] = useState<string | null>(null)
  const [page, setPage] = useState(0)
  const groups = new Map<string, ReviewTurn[]>()
  for (const turn of turns) {
    const group = groups.get(turn.next_step) ?? []
    group.push(turn)
    groups.set(turn.next_step, group)
  }
  const patterns = [...groups.entries()].sort((a, b) => b[1].length - a[1].length)
  const timeline = selected === null ? turns : groups.get(selected) ?? []
  const pageCount = Math.ceil(timeline.length / PAGE_SIZE)

  if (!turns.length) return <p className="empty">No derived dialogue trace is stored for this session.</p>

  return <div className="space-y-4">
    <Card>
      <CardHeader><CardTitle>Coaching patterns</CardTitle></CardHeader>
      <CardContent className="space-y-3">
        {patterns.map(([advice, group]) => <button
          key={advice}
          type="button"
          aria-pressed={selected === advice}
          className="block w-full rounded-md border p-3 text-left text-sm hover:bg-muted aria-pressed:border-primary"
          onClick={() => {
            setSelected(selected === advice ? null : advice)
            setPage(0)
          }}
        >
          <span className="flex flex-wrap justify-between gap-2">
            <span>{advice}</span>
            <span className="tabular-nums text-muted-foreground">{group.length} of {turns.length} turns</span>
          </span>
          <span className="mt-2 block h-1.5 overflow-hidden rounded-full bg-muted" aria-hidden="true">
            <span className="block h-full bg-violet-500" style={{ width: `${group.length / turns.length * 100}%` }} />
          </span>
        </button>)}
      </CardContent>
    </Card>
    <details className="rounded-xl border bg-card" open={selected !== null || undefined}>
      <summary className="cursor-pointer p-4 font-medium">Turn timeline · {timeline.length} turns</summary>
      <ol className="divide-y border-t">
        {timeline.slice(page * PAGE_SIZE, (page + 1) * PAGE_SIZE).map(turn => <li key={turn.turn}>
          <details>
            <summary className="cursor-pointer px-4 py-3 text-sm">
              <strong>Turn {turn.turn}</strong><span className="ml-2 text-muted-foreground">{turn.impact}</span>
            </summary>
            <div className="space-y-2 px-4 pb-4 text-sm">
              <p>{turn.user_summary}</p>
              <p>{turn.agent_summary}</p>
              <p><strong>Next step</strong> {turn.next_step}</p>
            </div>
          </details>
        </li>)}
      </ol>
      {pageCount > 1 && <nav aria-label="Timeline pages" className="flex flex-wrap items-center justify-between gap-2 border-t p-4">
        <Button variant="outline" size="sm" disabled={page === 0} onClick={() => setPage(page - 1)}>Previous</Button>
        <span className="text-sm text-muted-foreground">Page {page + 1} of {pageCount}</span>
        <Button variant="outline" size="sm" disabled={page + 1 >= pageCount} onClick={() => setPage(page + 1)}>Next</Button>
      </nav>}
    </details>
  </div>
}
