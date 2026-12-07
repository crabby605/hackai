import { getJson, isDemoModeEnabled } from "@/app/lib/api"
import { getDemoSessions } from "@/app/lib/demo-sessions"
import { buttonVariants } from "@/components/ui/button"
import { cn } from "@/lib/utils"
import { CoachSummary, type CoachSummaryData } from "@/components/coach-summary"
import { EpisodeFeed, type Episode } from "./episode-feed"

export default async function StrugglesPage() {
  let [episodes, coach] = await Promise.all([
    getJson<Episode[]>("/api/v1/episodes?limit=20&offset=0"),
    getJson<CoachSummaryData>("/api/v1/coach"),
  ])
  if ((await isDemoModeEnabled()) && !episodes) {
    episodes = getDemoSessions().map(session => ({
      id: session.id,
      session_titles: [session.title],
      harness: session.harness,
      project_name: session.project,
      started_at: session.startedAt,
      ended_at: session.endedAt,
      attempts: session.attempts,
      resolved: session.resolved,
      credited_seconds: session.creditedSeconds,
      human_seconds: session.humanSeconds,
      agent_seconds: session.agentSeconds,
    }))
  }
  if (!episodes) return <section className="state-card"><p className="eyebrow">Sessions</p><h1>Your session history is temporarily unavailable.</h1><p>Please try again in a moment.</p><a className={cn(buttonVariants({ variant: "outline" }))} href="/struggles">Try again</a></section>
  return <section className="data-page"><div className="page-heading"><div><h1>Sessions</h1></div><a className={buttonVariants({ variant: "outline", size: "sm" })} href="/evidence">Shared evidence</a></div><div className="summary-line">Recent sessions · older sessions load as you scroll</div><CoachSummary coach={coach} /><EpisodeFeed initialEpisodes={episodes} /></section>
}
