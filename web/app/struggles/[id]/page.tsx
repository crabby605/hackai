import { TurnReview, type ReviewTurn } from "./turn-review"
import { ActivityTimePie, type ActivitySeconds } from "@/components/activity-time-pie"
import { getJsonResult, isDemoModeEnabled } from "@/app/lib/api"
import { Badge } from "@/components/ui/badge"
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card"
import Link from "next/link"

type SessionImprovement = {
  activity_seconds?: ActivitySeconds | null
  agent_name: string
  project_name?: string | null
  session_titles?: string[]
  started_at?: string
  ended_at?: string
  pesdo_score_permille: number | null
  pesdo_delta: number | null
  human_seconds: number
  agent_seconds: number
  credited_seconds: number
  resolved: boolean
  turns: ReviewTurn[]
}

function duration(seconds: number | undefined) {
  if (seconds == null) return "—"
  const minutes = Math.floor(seconds / 60)
  return minutes < 60 ? `${minutes}m ${seconds % 60}s` : `${Math.floor(minutes / 60)}h ${minutes % 60}m`
}

export default async function SessionImprovementPage({ params }: { params: Promise<{ id: string }> }) {
  const { id } = await params
  const result = await getJsonResult<SessionImprovement>(`/api/v1/episodes/${encodeURIComponent(id)}/improvement`)
  let session = result.ok ? result.data : null
  if (!session && (await isDemoModeEnabled()) && id === "preview-1") {
    session = {
      agent_name: "Codex",
      pesdo_score_permille: 824,
      pesdo_delta: 53,
      human_seconds: 1260,
      agent_seconds: 720,
      credited_seconds: 1980,
      resolved: true,
      activity_seconds: { writing: 360, reading: 480, waiting: 600 },
      turns: [{
        turn: 1,
        user_summary: "You described the failure and gave a success criterion.",
        agent_summary: "The agent ran a check after the change.",
        impact: "The check passed.",
        next_step: "Add the original failure to your regression cases.",
      }],
    }
  }
  if (!session) {
    if (!result.ok && result.status === 401) {
      const next = encodeURIComponent(`/struggles/${encodeURIComponent(id)}`)
      return <section className="state-card"><h1>Sign in to review this session</h1><Link href={`/login?and=${next}`}>Sign in</Link></section>
    }
    const missing = !result.ok && result.status === 404
    return <section className="state-card"><h1>{missing ? "Session not found" : "Session review unavailable"}</h1><Link href="/struggles">Back to sessions</Link></section>
  }
  const delta = session.pesdo_delta == null ? "First scored session" : `${session.pesdo_delta > 0 ? "+" : ""}${session.pesdo_delta / 10} percentage points`

  const recordedSeconds = session.human_seconds + session.agent_seconds
  const humanPercent = recordedSeconds > 0 ? session.human_seconds / recordedSeconds * 100 : 0
  const start = session.started_at ? new Date(session.started_at) : null
  const end = session.ended_at ? new Date(session.ended_at) : null
  const elapsed = start && end ? Math.max(0, Math.floor((end.getTime() - start.getTime()) / 1000)) : null

  return <section className="data-page w-full min-w-0 space-y-6">
    <Link className="text-sm underline" href="/struggles">All sessions</Link>
    <header className="flex min-w-0 flex-wrap items-start justify-between gap-3">
      <div className="min-w-0">
        {session.project_name && <p className="eyebrow">{session.project_name}</p>}
        <h1 className="break-words text-3xl font-semibold">{session.session_titles?.join(" · ") || "Session overview"}</h1>
        <p className="mt-2 text-sm text-muted-foreground">{session.agent_name} · {session.turns.length} recorded turns</p>
        {start && end && Number.isFinite(elapsed) && <p className="mt-1 text-sm text-muted-foreground">
          {start.toLocaleString()} to {end.toLocaleString()} · {duration(elapsed ?? undefined)} elapsed
        </p>}
      </div>
      {session.resolved != null && <Badge variant="outline">{session.resolved ? "Resolved" : "Needs review"}</Badge>}
    </header>
    <div className="grid gap-3 sm:grid-cols-2 lg:grid-cols-4">
      <Card><CardHeader><CardTitle>Hacker Score</CardTitle></CardHeader><CardContent><strong>{session.pesdo_score_permille == null ? "—" : `${session.pesdo_score_permille / 10}%`}</strong>{session.pesdo_score_permille != null && <p className="item-meta">{delta}</p>}</CardContent></Card>
      <Card><CardHeader><CardTitle>Credited time</CardTitle></CardHeader><CardContent>{duration(session.credited_seconds)}</CardContent></Card>
      <Card><CardHeader><CardTitle>Human activity</CardTitle></CardHeader><CardContent>{duration(session.human_seconds)}</CardContent></Card>
      <Card><CardHeader><CardTitle>Estimated agent runtime</CardTitle></CardHeader><CardContent>{duration(session.agent_seconds)}</CardContent></Card>
    </div>
    {recordedSeconds > 0 && <Card>
      <CardHeader><CardTitle>Recorded activity</CardTitle></CardHeader>
      <CardContent className="space-y-2">
        <div className="flex h-3 overflow-hidden rounded-full bg-muted" aria-hidden="true">
          <span className="bg-emerald-500" style={{ width: `${humanPercent}%` }} />
          <span className="bg-violet-500" style={{ width: `${100 - humanPercent}%` }} />
        </div>
        <div className="flex flex-wrap justify-between gap-2 text-sm">
          <span>Human activity · {Math.round(humanPercent)}%</span>
          <span>Estimated agent runtime · {100 - Math.round(humanPercent)}%</span>
        </div>
      </CardContent>
    </Card>}
    {Object.values(session.activity_seconds ?? {}).some(seconds => seconds > 0) && <ActivityTimePie totals={session.activity_seconds} />}
    <TurnReview turns={session.turns} />
  </section>
}
