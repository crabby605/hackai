import { TurnReview, type ReviewTurn, type UnlinkedProjectFeedback } from "./turn-review"
import { ActivityTimePie, type ActivitySeconds } from "@/components/activity-time-pie"
import { getJsonResult, isDemoModeEnabled } from "@/app/lib/api"
import { Badge } from "@/components/ui/badge"
import { TechnologyMark } from "@/components/technology-mark"
import Link from "next/link"
import { getDemoSession } from "@/app/lib/demo-sessions"
import { LocalizedDateTime } from "@/components/localized-date-time"
import { parseTimestamp } from "@/lib/local-time"

type SessionImprovement = {
  activity_seconds?: ActivitySeconds | null
  agent_name: string
  primary_language?: string | null
  project_name?: string | null
  session_titles?: string[]
  started_at?: string
  ended_at?: string
  pesdo_score_permille: number | null
  pesdo_delta: number | null
  human_seconds: number
  agent_seconds: number
  credited_seconds: number
  pre_init_review_status?: "not_applicable" | "pending" | "approved" | "rejected"
  pending_review_seconds?: number
  resolved: boolean
  turns: ReviewTurn[]
  project_feedback?: UnlinkedProjectFeedback[]
  session_blocks?: { id: string; started_at: string }[]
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
  const demo = getDemoSession(id)
  if (!session && (await isDemoModeEnabled()) && demo) {
    const endMs = new Date(demo.endedAt).getTime()
    const startMs = new Date(demo.startedAt).getTime()
    session = {
      project_name: demo.project,
      session_titles: [demo.title],
      started_at: new Date(startMs).toISOString(),
      ended_at: new Date(endMs).toISOString(),
      agent_name: demo.harness,
      primary_language: demo.language,
      pesdo_score_permille: demo.score,
      pesdo_delta: demo.delta,
      human_seconds: demo.humanSeconds,
      agent_seconds: demo.agentSeconds,
      credited_seconds: demo.creditedSeconds,
      pre_init_review_status: demo.pendingReviewSeconds > 0 ? "pending" : "not_applicable",
      pending_review_seconds: demo.pendingReviewSeconds,
      resolved: demo.resolved,
      project_feedback: [],
      activity_seconds: { writing: Math.round(demo.humanSeconds * 0.35), reading: Math.round(demo.humanSeconds * 0.4), waiting: Math.round(demo.agentSeconds * 0.2) },
      turns: [
        { turn: 1, user_summary: "You described the task and gave a success criterion.", agent_summary: "The agent inspected the relevant code.", impact: "The work started with a clear target.", next_step: "Keep the verification criterion visible." },
        ...Array.from({ length: 32 }, (_, index) => ({
          turn: index + 12,
          user_summary: "You gave a specific direction for the next change.",
          agent_summary: index % 8 === 7 ? "The agent applied the change and checked the result." : "The agent continued the requested implementation.",
          impact: index % 8 === 7 ? "A verification point was reached." : "The session moved forward with the same direction.",
          next_step: index % 8 === 7 ? "Check the new behavior before proceeding." : "Continue with the same concrete goal.",
        })),
        { turn: 44, user_summary: "You confirmed the final behavior against the original criterion.", agent_summary: "The final check passed.", impact: "The session reached a verified result.", next_step: "Record what changed and move on." },
      ],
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
  const start = session.started_at ? parseTimestamp(session.started_at) : null
  const end = session.ended_at ? parseTimestamp(session.ended_at) : null
  const elapsed = start && end ? Math.max(0, Math.floor((end.getTime() - start.getTime()) / 1000)) : null

  return <section className="data-page w-full min-w-0 space-y-6">
    <Link className="text-sm underline" href="/struggles">All sessions</Link>
    <section className="session-review-hero" aria-label="Session overview">
      <header className="session-review-heading">
        <div className="min-w-0">
          <h1 className="break-words">{session.session_titles?.join(" · ") || "Session overview"}</h1>
          <div className="session-review-meta">
            {session.project_name && <span>{session.project_name}</span>}
            <span><TechnologyMark kind="harness" value={session.agent_name} className="size-4"/>{session.agent_name}</span>
            {session.primary_language && <span><TechnologyMark kind="language" value={session.primary_language} className="size-4"/>{session.primary_language}</span>}
            <span>{session.turns.length} turns</span>
          </div>
          {start && end && Number.isFinite(elapsed) && <p className="session-review-date"><LocalizedDateTime value={start.toISOString()} /> to <LocalizedDateTime value={end.toISOString()} /> · {duration(elapsed ?? undefined)} elapsed</p>}
        </div>
        {session.pre_init_review_status === "pending" ? <Badge variant="outline" className="pending-review-badge">Needs authenticity review</Badge> : session.resolved != null && <Badge variant="outline">{session.resolved ? "Resolved" : "Needs review"}</Badge>}
      </header>
      <div className="session-review-summary">
          <div className={`session-review-credit${session.pre_init_review_status === "pending" ? " pending-review-panel" : ""}`}><span>{session.pre_init_review_status === "pending" ? "Human time awaiting review" : "Human time credited"}</span><strong>{duration(session.pre_init_review_status === "pending" ? Math.min(session.pending_review_seconds ?? 0, session.human_seconds) : session.credited_seconds)}</strong>
          {recordedSeconds > 0 && <><div className="session-review-bar" aria-hidden="true"><i style={{ width: `${humanPercent}%` }} /><i style={{ width: `${100 - humanPercent}%` }} /></div><small>Human activity {Math.round(humanPercent)}% · Agent runtime estimate {100 - Math.round(humanPercent)}% (not credited)</small></>}
        </div>
        <div className="session-review-metrics">
          <div><span>Hacker Score</span><strong>{session.pesdo_score_permille == null ? "—" : `${session.pesdo_score_permille / 10}%`}</strong><small>{session.pesdo_score_permille == null ? "Not scored" : delta}</small></div>
          <div><span>Human activity</span><strong>{duration(session.human_seconds)}</strong><small>Observed human time</small></div>
          <div><span>Agent runtime</span><strong>{duration(session.agent_seconds)}</strong><small>Estimate · not credited</small></div>
        </div>
      </div>
    </section>
    {(session.session_blocks?.length ?? 0) > 1 && <nav aria-label="Activity blocks in this session" className="flex flex-wrap items-center gap-2 text-sm"><span className="text-muted-foreground">This session has {session.session_blocks?.length} activity blocks:</span>{session.session_blocks?.map(block => <Link key={block.id} href={`/struggles/${encodeURIComponent(block.id)}`} aria-current={block.id === id ? "page" : undefined} className={block.id === id ? "font-semibold" : "underline underline-offset-4"}><LocalizedDateTime value={block.started_at} /></Link>)}</nav>}
    {Object.values(session.activity_seconds ?? {}).some(seconds => seconds > 0) && <ActivityTimePie totals={session.activity_seconds} />}
    <TurnReview turns={session.turns} projectFeedback={session.project_feedback} />
  </section>
}
