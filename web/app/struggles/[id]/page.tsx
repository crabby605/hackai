import { ActivityTimePie, type ActivitySeconds } from "@/components/activity-time-pie"
import { getJsonResult, isDemoModeEnabled } from "@/app/lib/api"
import { Badge } from "@/components/ui/badge"
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card"
import Link from "next/link"

type SessionImprovement = {
  activity_seconds?: ActivitySeconds | null
  agent_name: string
  pesdo_score_permille: number | null
  pesdo_delta: number | null
  human_seconds: number
  agent_seconds: number
  credited_seconds: number
  resolved: boolean
  turns: { turn: number; user_summary: string; agent_summary: string; impact: string; next_step: string }[]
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

  return <section className="data-page space-y-6">
    <Link className="text-sm underline" href="/struggles">All sessions</Link>
    <header className="page-heading">
      <div><h1>Session review</h1><p className="heading-copy">{session.agent_name} · {session.turns.length} recorded turns</p></div>
      {session.resolved != null && <Badge variant="outline">{session.resolved ? "Resolved" : "Needs review"}</Badge>}
    </header>
    <div className="grid gap-3 sm:grid-cols-2 lg:grid-cols-4">
      <Card><CardHeader><CardTitle>Hacker Score</CardTitle></CardHeader><CardContent><strong>{session.pesdo_score_permille == null ? "—" : `${session.pesdo_score_permille / 10}%`}</strong>{session.pesdo_score_permille != null && <p className="item-meta">{delta}</p>}</CardContent></Card>
      <Card><CardHeader><CardTitle>Credited time</CardTitle></CardHeader><CardContent>{duration(session.credited_seconds)}</CardContent></Card>
      <Card><CardHeader><CardTitle>Human activity</CardTitle></CardHeader><CardContent>{duration(session.human_seconds)}</CardContent></Card>
      <Card><CardHeader><CardTitle>Agent activity</CardTitle></CardHeader><CardContent>{duration(session.agent_seconds)}</CardContent></Card>
    </div>
    <ActivityTimePie totals={session.activity_seconds} />
    <h2>Turn timeline</h2>
    {session.turns.length ? <ol className="space-y-3">{session.turns.map((turn) => <li key={turn.turn}>
      <Card><CardHeader><CardTitle>Turn {turn.turn}</CardTitle></CardHeader><CardContent className="space-y-2">
        <p>{turn.user_summary}</p><p>{turn.agent_summary}</p><p>{turn.impact}</p>
        <p><strong>Next step</strong> {turn.next_step}</p>
      </CardContent></Card>
    </li>)}</ol> : <p className="empty">Turn-by-turn data will appear after this session’s dialogue syncs.</p>}
  </section>
}
