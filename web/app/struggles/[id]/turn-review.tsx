"use client"

import { LocalizedDateTime } from "@/components/localized-date-time"
import { useState } from "react"
import { Button } from "@/components/ui/button"
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card"

export type ReviewTurn = {
  turn: number
  user_summary: string
  agent_summary: string
  impact: string
  next_step: string
  annotations?: TurnAnnotation[]
}

type TurnAnnotation = { kind: "advisory" | "feedback"; label: string | null; note: string | null; recorded_at: string | null; applied: boolean }
export type UnlinkedProjectFeedback = { feedback: string; label: string | null; recorded_at: string }

type TurnGroup = { turns: ReviewTurn[]; first: ReviewTurn; last: ReviewTurn }

function collapseRepeats(turns: ReviewTurn[]): TurnGroup[] {
  const sorted = [...turns].sort((a, b) => a.turn - b.turn)
  const groups: TurnGroup[] = []
  for (const turn of sorted) {
    const last = groups.at(-1)
    const previous = last?.last
    const hasAnnotation = (turn.annotations ?? []).length > 0
    const previousHasAnnotation = (previous?.annotations ?? []).length > 0
    const sameSummary = previous && previous.turn + 1 === turn.turn
      && previous.user_summary === turn.user_summary
      && !hasAnnotation && !previousHasAnnotation
    if (sameSummary && last) {
      last.last = turn
      last.turns.push(turn)
    } else {
      groups.push({ turns: [turn], first: turn, last: turn })
    }
  }
  return groups
}

function repeatedValues(turns: ReviewTurn[], field: "agent_summary" | "impact" | "next_step") {
  const groups: Array<{ value: string; first: number; last: number }> = []
  for (const turn of turns) {
    const value = turn[field]
    const previous = groups.at(-1)
    if (previous?.value === value && previous.last + 1 === turn.turn) previous.last = turn.turn
    else groups.push({ value, first: turn.turn, last: turn.turn })
  }
  return groups
}

function annotationsFor(turns: ReviewTurn[]) {
  const grouped = new Map<string, { annotation: TurnAnnotation; turnNumbers: number[] }>()
  for (const turn of turns) {
    for (const annotation of turn.annotations ?? []) {
      const key = `${annotation.kind}\u0000${annotation.recorded_at ?? ""}\u0000${annotation.label ?? ""}\u0000${annotation.note ?? ""}`
      const item = grouped.get(key) ?? { annotation, turnNumbers: [] }
      if (!item.turnNumbers.includes(turn.turn)) item.turnNumbers.push(turn.turn)
      grouped.set(key, item)
    }
  }
  return [...grouped.values()]
}

function annotationBadges(turns: ReviewTurn[]) {
  const badges = new Map<string, TurnAnnotation>()
  for (const turn of turns) {
    for (const annotation of turn.annotations ?? []) {
      badges.set(`${annotation.kind}:${annotation.label ?? ""}`, annotation)
    }
  }
  return [...badges.values()]
}

function annotationTurns(turnNumbers: number[]) {
  const sorted = [...turnNumbers].sort((a, b) => a - b)
  if (sorted.length > 1 && sorted.every((turn, index) => index === 0 || turn === sorted[index - 1] + 1)) {
    return `Turns ${sorted[0]}–${sorted.at(-1)}`
  }
  return `${sorted.length === 1 ? "Turn" : "Turns"} ${sorted.join(", ")}`
}

const PAGE_SIZE = 20

export function TurnReview({ turns, projectFeedback = [] }: { turns: ReviewTurn[]; projectFeedback?: UnlinkedProjectFeedback[] }) {
  const [selected, setSelected] = useState<string | null>(null)
  const [page, setPage] = useState(0)
  const groups = new Map<string, ReviewTurn[]>()
  for (const turn of turns) {
    const group = groups.get(turn.next_step) ?? []
    group.push(turn)
    groups.set(turn.next_step, group)
  }
  const patterns = [...groups.entries()].sort((a, b) => b[1].length - a[1].length)
  const selectedTurns = (selected === null ? turns : groups.get(selected) ?? []).toSorted((a, b) => a.turn - b.turn)
  const timeline = collapseRepeats(selectedTurns)
  const pageCount = Math.ceil(timeline.length / PAGE_SIZE)

  if (!turns.length) return <p className="empty">No derived dialogue trace is stored for this session.</p>

  return <div className="space-y-4">
    {projectFeedback.length > 0 && <Card>
      <CardHeader><CardTitle>Project feedback · not linked to a specific turn</CardTitle></CardHeader>
      <CardContent className="grid gap-3 sm:grid-cols-2">
        {projectFeedback.map((item, index) => <article key={`${item.recorded_at}-${index}`} className="rounded-lg border bg-muted/30 p-3 text-sm">
          <p className="mb-2 flex flex-wrap gap-2 text-xs text-muted-foreground">
            <LocalizedDateTime value={item.recorded_at} />
            {item.label && <span className="capitalize">{item.label}</span>}
          </p>
          <p className="m-0">{item.feedback}</p>
        </article>)}
      </CardContent>
    </Card>}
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
            <span className="block h-full bg-primary" style={{ width: `${group.length / turns.length * 100}%` }} />
          </span>
        </button>)}
      </CardContent>
    </Card>
    <details className="rounded-xl border bg-card" open={selected !== null || undefined}>
      <summary className="cursor-pointer p-4 font-medium">Turn timeline · {selectedTurns.length} turns</summary>
      <ol className="divide-y border-t">
        {timeline.slice(page * PAGE_SIZE, (page + 1) * PAGE_SIZE).map(({ turns: groupTurns, first, last }) => {
          const annotations = annotationsFor(groupTurns)
          return <li key={`${first.turn}-${last.turn}`} className={`grid gap-3 px-4 py-3 ${annotations.length ? "md:grid-cols-[minmax(0,1fr)_minmax(16rem,0.42fr)]" : "grid-cols-1"}`}>
            <div className="relative min-w-0 border-l pl-5">
              <span aria-hidden="true" className="absolute -left-[0.4rem] top-3 size-3 rounded-full border-2 border-background bg-foreground" />
              <details>
                <summary className="cursor-pointer py-1 text-sm">
                  <strong>{groupTurns.length > 1 ? `Turns ${first.turn}–${last.turn}` : `Turn ${first.turn}`}</strong>
                  {groupTurns.length > 1 && <span className="ml-2 text-muted-foreground">{groupTurns.length} similar turns</span>}
                  {annotationBadges(groupTurns).map(annotation => <span key={`${annotation.kind}-${annotation.label}`} className="ml-2 inline-flex rounded border border-border px-2 py-0.5 text-xs text-primary">{annotation.kind === "advisory" ? "Annotation" : "Feedback"}{annotation.label ? ` · ${annotation.label}` : ""}</span>)}
                </summary>
                <div className="space-y-2 pb-2 pt-1 text-sm">
                  <p><strong>You</strong> {first.user_summary}</p>
                  {repeatedValues(groupTurns, "agent_summary").map(item => <p key={`agent-${item.first}`}><strong>Agent</strong> {item.value}{item.first !== item.last && <span className="text-muted-foreground"> · Turns {item.first}–{item.last}</span>}</p>)}
                  {repeatedValues(groupTurns, "impact").map(item => <p key={`impact-${item.first}`}><strong>Impact</strong> {item.value}{item.first !== item.last && <span className="text-muted-foreground"> · Turns {item.first}–{item.last}</span>}</p>)}
                  {repeatedValues(groupTurns, "next_step").map(item => <p key={`next-${item.first}`}><strong>Next step</strong> {item.value}{item.first !== item.last && <span className="text-muted-foreground"> · Turns {item.first}–{item.last}</span>}</p>)}
                </div>
              </details>
            </div>
            {annotations.length > 0 && <aside className="space-y-2 md:pt-1" aria-label="Feedback and annotations for these turns">
              {annotations.map(({ annotation, turnNumbers }) => <div key={`${annotation.recorded_at}-${annotation.label}-${annotation.note}`} className="rounded-lg border bg-muted/30 p-3 text-sm">
                <p className="m-0 text-xs font-medium text-muted-foreground">{annotation.kind === "advisory" ? "Annotation" : "Agent feedback"} · {annotationTurns(turnNumbers)}{annotation.kind === "advisory" ? ` · ${annotation.applied ? "Verified" : "Awaiting review"}` : ""}{annotation.recorded_at && <> · <LocalizedDateTime value={annotation.recorded_at} /></>}</p>
                {annotation.note && <p className="mb-0 mt-2">{annotation.note}</p>}
              </div>)}
            </aside>}
          </li>
        })}
      </ol>
      {pageCount > 1 && <nav aria-label="Timeline pages" className="flex flex-wrap items-center justify-between gap-2 border-t p-4">
        <Button variant="outline" size="sm" disabled={page === 0} onClick={() => setPage(page - 1)}>Previous</Button>
        <span className="text-sm text-muted-foreground">Page {page + 1} of {pageCount}</span>
        <Button variant="outline" size="sm" disabled={page + 1 >= pageCount} onClick={() => setPage(page + 1)}>Next</Button>
      </nav>}
    </details>
  </div>
}
