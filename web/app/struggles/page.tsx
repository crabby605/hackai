import { getJson, isDemoModeEnabled } from "@/app/lib/api"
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
    episodes = [
      { id: "demo-1", started_at: "2026-11-25 13:30", ended_at: "2026-11-25 14:50", attempts: 2, resolved: true, credited_seconds: 4_800, human_seconds: 2_820, agent_seconds: 1_980 },
      { id: "demo-2", started_at: "2026-11-24 10:20", ended_at: "2026-11-24 11:45", attempts: 3, resolved: true, credited_seconds: 5_100, human_seconds: 2_760, agent_seconds: 2_340 },
      { id: "demo-3", started_at: "2026-11-22 12:10", ended_at: "2026-11-22 13:20", attempts: 2, resolved: false, credited_seconds: 4_200, human_seconds: 2_520, agent_seconds: 1_680 },
      { id: "demo-4", started_at: "2026-11-21 10:30", ended_at: "2026-11-21 11:15", attempts: 1, resolved: true, credited_seconds: 2_700, human_seconds: 540, agent_seconds: 2_160 },
      { id: "demo-5", started_at: "2026-11-19 15:10", ended_at: "2026-11-19 16:45", attempts: 4, resolved: true, credited_seconds: 5_700, human_seconds: 3_180, agent_seconds: 2_520 },
    ]
  }
  if (!episodes) return <section className="state-card"><p className="eyebrow">Episodes</p><h1>Your episode history is temporarily unavailable.</h1><p>Please try again in a moment.</p><a className={cn(buttonVariants({ variant: "outline" }))} href="/struggles">Try again</a></section>
  return <section className="data-page"><div className="page-heading"><div><h1>Sessions</h1></div></div><div className="summary-line">Recent sessions · older sessions load as you scroll</div><CoachSummary coach={coach} /><EpisodeFeed initialEpisodes={episodes} /></section>
}
