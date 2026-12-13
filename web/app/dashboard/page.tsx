import { ProjectFeedback, type ProjectFeedbackItem } from "@/components/project-feedback"
import { getDemoSessions } from "@/app/lib/demo-sessions"
import { type ActivitySeconds } from "@/components/activity-time-pie"
import { GitHubStatsButtons } from "@/components/github-stats-buttons"
import { getJson, getJsonResult, isDemoModeEnabled } from "@/app/lib/api"
import { Badge } from "@/components/ui/badge"
import { buttonVariants } from "@/components/ui/button"
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card"
import { CoachSummary, type CoachSummaryData } from "@/components/coach-summary"
import { DashboardUsageOverview } from "@/components/dashboard-usage-overview"
import { DashboardLiveUpdates } from "@/components/dashboard-live-updates"
import { TechnologyMark } from "@/components/technology-mark"
import type { DashboardEpisode, DashboardUsage } from "@/app/lib/dashboard-usage"
import { weightedHackerScore } from "@/app/lib/dashboard-data.mjs"
import { DashboardSessionList } from "@/components/dashboard-session-list"
import { LocalizedDateTime } from "@/components/localized-date-time"
import { getDemoUsage } from "@/app/lib/demo-sessions"
import Link from "next/link"
import { redirect } from "next/navigation"

interface Me { needs_username?: boolean; display_name: string | null; username: string; profile_public: boolean }
interface DashboardStats { human_ratio_permille: number; agent_ratio_permille: number; struggle_episodes: number; mean_pesdo: number | null }
interface Episode extends DashboardEpisode { activity_seconds?: ActivitySeconds | null }
interface Project { id: number; name: string; total_seconds: number; human_seconds: number; agent_seconds: number; last_active: string | null; avg_pesdo_score_permille?: number | null }
interface DashboardInsights { most_used_harness: string | null; primary_language: string | null; most_active_day: string | null; pesdo_score_permille: number | null }

// Optional during server rollout. Existing episode/project data remains useful
// if an older server does not expose the snapshot yet.
interface DashboardSnapshot {
  last_sync_at?: string | null
  sync_status?: "synced" | "waiting_for_first_sync" | null
  total_human_seconds?: number | null
  total_agent_seconds?: number | null
  prompt_count?: number | null
  prompt_slop_permille?: number | null
  activity_seconds?: ActivitySeconds | null
  input_tokens?: number | null
  output_tokens?: number | null
  subagent_calls?: number | null
  feedback?: ProjectFeedbackItem[] | null
}

function formatDuration(seconds: number): string {
  const value = Math.max(0, Math.floor(seconds))
  const hours = Math.floor(value / 3600)
  const minutes = Math.floor((value % 3600) / 60)
  return hours > 0 ? `${hours}h ${minutes}m` : `${minutes}m`
}

function compactCount(value: number): string {
  if (value >= 1_000_000) return `${(value / 1_000_000).toFixed(value >= 10_000_000 ? 0 : 1)}M`
  if (value >= 1_000) return `${(value / 1_000).toFixed(value >= 10_000 ? 0 : 1)}K`
  return value.toLocaleString()
}

export default async function DashboardPage() {
  let [viewerResult, statsResult, episodesResult, projectsResult, insights, coach, snapshot, usageResult] = await Promise.all([
    getJsonResult<Me>("/api/v1/me"),
    getJsonResult<DashboardStats>("/api/v1/dashboard/stats"),
    getJsonResult<Episode[]>("/api/v1/episodes"),
    getJsonResult<Project[]>("/api/v1/projects"),
    getJson<DashboardInsights>("/api/v1/dashboard/insights"),
    getJson<CoachSummaryData>("/api/v1/coach"),
    getJson<DashboardSnapshot>("/api/v1/dashboard/snapshot"),
    getJsonResult<DashboardUsage>(`/api/v1/dashboard/usage?from_ms=${Date.now() - 7 * 86_400_000}&to_ms=${Date.now()}`),
  ])

  let me = viewerResult.ok ? viewerResult.data : null
  let stats = statsResult.ok ? statsResult.data : null
  let episodes = episodesResult.ok ? episodesResult.data : null
  let projects = projectsResult.ok ? projectsResult.data : null
  let usage = usageResult.ok ? usageResult.data : null
  const usingDemo = (await isDemoModeEnabled()) && (!me || !stats)
  if (usingDemo) {
    const demoSessions = getDemoSessions()
    usage = getDemoUsage(Date.now() - 7 * 86_400_000, Date.now())
    me = { display_name: "Demo Builder", username: "demo-builder", profile_public: false }
    stats = { human_ratio_permille: 640, agent_ratio_permille: 360, struggle_episodes: 3, mean_pesdo: 782 }
    episodes = demoSessions.map((episode, index) => ({
      id: episode.id,
      started_at: episode.startedAt,
      session_titles: [episode.title],
      harness: episode.harness,
      project_name: episode.project,
      human_seconds: episode.humanSeconds,
      agent_seconds: episode.agentSeconds,
      attempts: episode.attempts,
      resolved: episode.resolved,
      credited_seconds: episode.creditedSeconds,
      pre_init_review_status: episode.pendingReviewSeconds > 0 ? "pending" : "not_applicable",
      pending_review_seconds: episode.pendingReviewSeconds,
      pesdo_score_permille: episode.score,
      ...(index === 0 ? { activity_seconds: { writing: 360, reading: 480, waiting: 600 } } : {}),
    }))
    projects = [
      { id: 1, name: "ironbind", total_seconds: 14_460, human_seconds: 8_640, agent_seconds: 5_820, last_active: new Date().toISOString(), avg_pesdo_score_permille: 782 },
      { id: 2, name: "hackai", total_seconds: 9_240, human_seconds: 5_940, agent_seconds: 3_300, last_active: new Date(Date.now() - 86_400_000).toISOString(), avg_pesdo_score_permille: 814 },
      { id: 3, name: "relay", total_seconds: 7_380, human_seconds: 4_560, agent_seconds: 2_820, last_active: new Date(Date.now() - 2 * 86_400_000).toISOString(), avg_pesdo_score_permille: 739 },
      { id: 4, name: "canvas-kit", total_seconds: 5_220, human_seconds: 3_180, agent_seconds: 2_040, last_active: new Date(Date.now() - 4 * 86_400_000).toISOString(), avg_pesdo_score_permille: 761 },
      { id: 5, name: "papertrail", total_seconds: 3_900, human_seconds: 2_160, agent_seconds: 1_740, last_active: new Date(Date.now() - 7 * 86_400_000).toISOString(), avg_pesdo_score_permille: 698 },
    ]
    insights = { most_used_harness: "Codex", primary_language: "TypeScript", most_active_day: "Today", pesdo_score_permille: 782 }
    snapshot = { last_sync_at: new Date().toISOString(), sync_status: "synced", total_human_seconds: 7_200, total_agent_seconds: 5_040, prompt_count: 42, prompt_slop_permille: 180, activity_seconds: { writing: 1_110, reading: 1_330, waiting: 410 }, input_tokens: 128_400, output_tokens: 31_200, subagent_calls: 7, feedback: [{ project_id: "2", project_name: "hackai", recorded_at: new Date().toISOString(), feedback: "You supplied concrete constraints and checked outcomes after each meaningful iteration." }] }
  }

  if (!usingDemo && [viewerResult, statsResult, episodesResult, projectsResult].some(result => !result.ok && result.status === 401)) {
    return <section className="state-card"><h1>Sign in to view your dashboard</h1><Link className={buttonVariants()} href="/login?and=%2Fdashboard">Sign in</Link></section>
  }
  if (!me || !stats || !episodes || !projects) {
    return <section className="state-card"><h1>Dashboard unavailable</h1><p>Try again in a moment.</p><Link className={buttonVariants({ variant: "outline" })} href="/dashboard">Try again</Link></section>
  }

  if (me.needs_username) redirect("/onboarding")

  const allEpisodes = episodes ?? []
  const allProjects = projects ?? []
  const waitingForFirstSync = allEpisodes.length === 0
    && (snapshot?.sync_status === "waiting_for_first_sync" || (!snapshot?.last_sync_at && allProjects.length === 0))

  if (waitingForFirstSync) {
    return <section className="dashboard space-y-4">
      <header className="dashboard-heading"><h1>Activity</h1><Badge variant="secondary">Waiting for first sync</Badge></header>
      <Card aria-labelledby="first-project">
        <CardHeader><CardTitle id="first-project">Track your first project</CardTitle></CardHeader>
        <CardContent className="space-y-4">
          <ol className="list-decimal space-y-2 pl-5 text-sm">
            <li><strong>Install HackAI.</strong> Choose your operating system on the setup page.</li>
            <li><strong>Connect your CLI.</strong> Sign in with your browser or download a project API key config.</li>
            <li><strong>Start tracking.</strong> From your Git project folder, run <code>hackai track --dashboard</code>, then <code>hackai sync</code>.</li>
          </ol>
          <div className="flex flex-wrap gap-2">
            <Link href="/downloads?setup=1" className={buttonVariants()}>Install and connect HackAI</Link>
            <a href="/dashboard" className={buttonVariants({ variant: "outline" })}>Check for first sync</a>
          </div>
        </CardContent>
      </Card>
    </section>
  }

  const recordedHumanSeconds = allEpisodes.reduce((sum, episode) => sum + episode.human_seconds, 0)
  const recordedAgentSeconds = allEpisodes.reduce((sum, episode) => sum + episode.agent_seconds, 0)
  const humanSeconds = snapshot?.total_human_seconds ?? recordedHumanSeconds
  const feedback = snapshot?.feedback ?? []
  const episodeSessions = allEpisodes.map(episode => ({
    id: episode.id,
    project: episode.project_name ?? "Unassigned project",
    title: episode.session_titles?.[0] ?? `Session ${episode.id}`,
    harness: episode.harness ?? "Other",
    started_at: episode.started_at,
    attempts: episode.attempts,
    human_seconds: episode.human_seconds,
    agent_seconds: episode.agent_seconds,
    credited_seconds: Math.min(episode.credited_seconds, episode.human_seconds),
    pre_init_review_status: episode.pre_init_review_status,
    pending_review_seconds: episode.pending_review_seconds,
    hacker_score_permille: episode.pesdo_score_permille,
  })).sort((a, b) => a.started_at.localeCompare(b.started_at))
  const fallbackHarnesses = [...episodeSessions.reduce((totals, session) => {
    const current = totals.get(session.harness) ?? { harness: session.harness, credited_seconds: 0, session_count: 0 }
    current.credited_seconds += session.credited_seconds
    current.session_count += 1
    totals.set(session.harness, current)
    return totals
  }, new Map<string, { harness: string; credited_seconds: number; session_count: number }>()).values()]
  const projectIds = new Map((projects ?? []).map(project => [project.name, project.id]))
  const fallbackProjects = [...episodeSessions.reduce((totals, session) => {
    if (session.project === "Unassigned project") return totals
    const current = totals.get(session.project) ?? { id: projectIds.get(session.project), name: session.project, credited_seconds: 0, session_count: 0, score_total: 0, score_weight: 0 }
    current.credited_seconds += session.credited_seconds
    current.session_count += 1
    if (session.hacker_score_permille != null && (session.hacker_score_permille !== 0 || session.attempts > 0 || session.human_seconds > 0)) {
      const weight = Math.max(session.attempts, 1)
      current.score_total += session.hacker_score_permille * weight
      current.score_weight += weight
    }
    totals.set(session.project, current)
    return totals
  }, new Map<string, { id?: number; name: string; credited_seconds: number; session_count: number; score_total: number; score_weight: number }>()).values()]
    .map(project => ({ id: project.id, name: project.name, credited_seconds: project.credited_seconds, session_count: project.session_count, hacker_score_permille: project.score_weight ? Math.round(project.score_total / project.score_weight) : null, main_language: null, auxiliary_languages: [] }))
  const usageForView: DashboardUsage = usage ?? {
    human_seconds: recordedHumanSeconds,
    agent_seconds: recordedAgentSeconds,
    credited_seconds: allEpisodes.reduce((sum, episode) => sum + Math.min(episode.credited_seconds, episode.human_seconds), 0),
    session_count: allEpisodes.length,
    prompt_count: allEpisodes.reduce((sum, episode) => sum + episode.attempts, 0),
    hacker_score_permille: weightedHackerScore(allEpisodes),
    main_language: null,
    auxiliary_languages: [],
    days: [],
    hours: [],
    sessions: episodeSessions,
    harnesses: fallbackHarnesses,
    projects: fallbackProjects,
    comparison: { latest: null, previous: null },
  }
  const syncLabel = snapshot?.last_sync_at ? "Synced" : "Waiting for sync"
  const inputTokens = Math.max(0, snapshot?.input_tokens ?? 0)
  const outputTokens = Math.max(0, snapshot?.output_tokens ?? 0)
  const totalTokens = inputTokens + outputTokens
  const approximateWords = Math.round(totalTokens * 0.75)
  const approximatePages = Math.round(approximateWords / 500)

  return <section className="dashboard">
    <DashboardLiveUpdates enabled={!usingDemo} />
    <DashboardUsageOverview initial={usageForView} initialPartial={usage == null} demo={usingDemo} syncLabel={syncLabel} />

    <Card className="ml-auto mt-3 w-full max-w-sm" aria-labelledby="token-usage-heading">
      <CardHeader className="pb-2">
        <CardTitle id="token-usage-heading" className="text-base">Model usage</CardTitle>
        <p className="text-xs text-muted-foreground">All time · supported harnesses</p>
      </CardHeader>
      <CardContent className="space-y-2">
        {totalTokens > 0 ? <>
          <p className="text-2xl font-normal tabular-nums">{compactCount(totalTokens)} <span className="text-sm text-muted-foreground">tokens</span></p>
          <dl className="grid grid-cols-2 gap-2 text-xs">
            <div><dt className="text-muted-foreground">Input</dt><dd className="tabular-nums">{compactCount(inputTokens)}</dd></div>
            <div><dt className="text-muted-foreground">Output</dt><dd className="tabular-nums">{compactCount(outputTokens)}</dd></div>
          </dl>
          <p className="text-xs text-muted-foreground">About {compactCount(approximateWords)} words · {compactCount(approximatePages)} pages of text, very roughly.</p>
        </> : <p className="text-sm text-muted-foreground">No token totals have been reported by your connected harnesses yet.</p>}
        {snapshot?.total_agent_seconds != null && snapshot.total_agent_seconds > 0 && <p className="border-t pt-2 text-xs text-muted-foreground">Agent runtime · {Math.round(snapshot.total_agent_seconds / 3600)} hr</p>}
      </CardContent>
    </Card>

    <div className="dashboard-grid">
      <section className="dashboard-section" aria-labelledby="recent-heading">
        <div className="section-heading"><div><h2 id="recent-heading">Recent sessions</h2></div><a href="/struggles">All sessions</a></div>
        <DashboardSessionList episodes={allEpisodes} />
      </section>
      <aside className="dashboard-section workflow-panel" aria-labelledby="workflow-heading">
        <div className="section-heading"><h2 id="workflow-heading">Details</h2></div>
        <dl className="signal-list">
          <div><dt>Human activity</dt><dd>{formatDuration(humanSeconds)}</dd></div>
          <div><dt title="Prompt submissions captured by harness hooks">Prompts captured</dt><dd>{snapshot?.prompt_count?.toLocaleString() ?? "—"}</dd></div>
          <div><dt title="Average classifier estimate across captured prompts">Prompt slop score</dt><dd>{snapshot?.prompt_slop_permille == null ? "—" : `${(snapshot.prompt_slop_permille / 10).toFixed(1)}%`}</dd></div>
          <div><dt>Subagent calls</dt><dd>{snapshot?.subagent_calls?.toLocaleString() ?? "—"}</dd></div>
          {insights?.most_used_harness && <div><dt>Top harness</dt><dd>{insights.most_used_harness}</dd></div>}
          {insights?.primary_language && <div><dt>Primary language</dt><dd>{insights.primary_language}</dd></div>}
        </dl>
      </aside>
    </div>


    <ProjectFeedback items={feedback} renderTime={value => <LocalizedDateTime value={value} />} sessionHref={id => `/struggles/${encodeURIComponent(id)}`} />
    <CoachSummary coach={coach} />
    <Card className="mt-3">
      <CardHeader><CardTitle>Share your stats</CardTitle></CardHeader>
      <CardContent className="flex flex-wrap items-center gap-2">
        {me.profile_public && <Link className={buttonVariants({ variant: "outline", size: "sm" })} href={`/profile/${encodeURIComponent(me.username)}`}>Public profile</Link>}
        <GitHubStatsButtons username={me.username} />
      </CardContent>
    </Card>
  </section>
}
