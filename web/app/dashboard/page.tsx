import { ActivityTimePie, type ActivitySeconds } from "@/components/activity-time-pie"
import { GitHubStatsButtons } from "@/components/github-stats-buttons"
import { getJson, getJsonResult, isDemoModeEnabled } from "@/app/lib/api"
import { Badge } from "@/components/ui/badge"
import { buttonVariants } from "@/components/ui/button"
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card"
import { CoachSummary, type CoachSummaryData } from "@/components/coach-summary"
import { ActivityOverviewChart } from "@/components/activity-overview-chart"
import Link from "next/link"

interface Me { display_name: string | null; username: string; profile_public: boolean }
interface DashboardStats { human_ratio_permille: number; agent_ratio_permille: number; struggle_episodes: number; mean_pesdo: number | null }
interface Episode { session_titles?: string[]; harness?: string | null; project_name?: string | null; activity_seconds?: ActivitySeconds | null; id: string; started_at: string; human_seconds: number; agent_seconds: number; attempts: number; resolved: boolean; credited_seconds: number; pesdo_score_permille: number | null }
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
  feedback?: Array<{ recorded_at: string; feedback: string; annotation_label?: string | null; episode_id?: string | null }> | null
}

function formatDuration(seconds: number): string {
  const value = Math.max(0, Math.floor(seconds))
  const hours = Math.floor(value / 3600)
  const minutes = Math.floor((value % 3600) / 60)
  return hours > 0 ? `${hours}h ${minutes}m` : `${minutes}m`
}

function formatTokens(tokens: number | null | undefined): string {
  if (tokens == null) return "—"
  if (tokens >= 1_000_000) return `${(tokens / 1_000_000).toFixed(1)}m`
  if (tokens >= 1_000) return `${(tokens / 1_000).toFixed(1)}k`
  return String(tokens)
}

function formatDate(value: string | null | undefined): string {
  if (!value) return "Not synced yet"
  const date = new Date(value)
  return Number.isNaN(date.getTime()) ? "Recently" : date.toLocaleString()
}


function chartLabel(value: string): string {
  const date = new Date(value)
  return Number.isNaN(date.getTime()) ? "Session" : date.toLocaleDateString(undefined, { month: "short", day: "numeric" })
}

function groupSessions(episodes: Episode[]) {
  const days = new Map<string, Map<string, Episode[]>>()
  for (const episode of episodes) {
    const day = episode.started_at.slice(0, 10)
    const harness = episode.harness?.trim().toLowerCase().replaceAll(" ", "-") || "Unknown harness"
    const groups = days.get(day) ?? new Map<string, Episode[]>()
    const sessions = groups.get(harness) ?? []
    sessions.push(episode)
    groups.set(harness, sessions)
    days.set(day, groups)
  }
  return days
}

export default async function DashboardPage() {
  let [viewerResult, statsResult, episodesResult, projectsResult, insights, coach, snapshot] = await Promise.all([
    getJsonResult<Me>("/api/v1/me"),
    getJsonResult<DashboardStats>("/api/v1/dashboard/stats"),
    getJsonResult<Episode[]>("/api/v1/episodes"),
    getJsonResult<Project[]>("/api/v1/projects"),
    getJson<DashboardInsights>("/api/v1/dashboard/insights"),
    getJson<CoachSummaryData>("/api/v1/coach"),
    getJson<DashboardSnapshot>("/api/v1/dashboard/snapshot"),
  ])

  let me = viewerResult.ok ? viewerResult.data : null
  let stats = statsResult.ok ? statsResult.data : null
  let episodes = episodesResult.ok ? episodesResult.data : null
  let projects = projectsResult.ok ? projectsResult.data : null
  const usingDemo = (await isDemoModeEnabled()) && (!me || !stats)
  if (usingDemo) {
    me = { display_name: "Demo Builder", username: "demo-builder", profile_public: false }
    stats = { human_ratio_permille: 640, agent_ratio_permille: 360, struggle_episodes: 3, mean_pesdo: 782 }
    episodes = [
      { id: "preview-1", started_at: new Date().toISOString(), human_seconds: 1260, agent_seconds: 720, attempts: 2, resolved: true, credited_seconds: 1980, pesdo_score_permille: 824, activity_seconds: { writing: 360, reading: 480, waiting: 600 } },
      { id: "preview-2", started_at: new Date(Date.now() - 86_400_000).toISOString(), human_seconds: 840, agent_seconds: 960, attempts: 3, resolved: true, credited_seconds: 1800, pesdo_score_permille: 771 },
      { id: "preview-3", started_at: new Date(Date.now() - 3 * 86_400_000).toISOString(), human_seconds: 1800, agent_seconds: 1080, attempts: 2, resolved: false, credited_seconds: 2880, pesdo_score_permille: 694 },
      { id: "preview-4", started_at: new Date(Date.now() - 5 * 86_400_000).toISOString(), human_seconds: 1260, agent_seconds: 1380, attempts: 4, resolved: true, credited_seconds: 2640, pesdo_score_permille: 736 },
      { id: "preview-5", started_at: new Date(Date.now() - 7 * 86_400_000).toISOString(), human_seconds: 2040, agent_seconds: 900, attempts: 1, resolved: true, credited_seconds: 2940, pesdo_score_permille: 748 },
    ]
    projects = [
      { id: 1, name: "ironbind", total_seconds: 14_460, human_seconds: 8_640, agent_seconds: 5_820, last_active: new Date().toISOString(), avg_pesdo_score_permille: 782 },
      { id: 2, name: "hackai", total_seconds: 9_240, human_seconds: 5_940, agent_seconds: 3_300, last_active: new Date(Date.now() - 86_400_000).toISOString(), avg_pesdo_score_permille: 814 },
      { id: 3, name: "relay", total_seconds: 7_380, human_seconds: 4_560, agent_seconds: 2_820, last_active: new Date(Date.now() - 2 * 86_400_000).toISOString(), avg_pesdo_score_permille: 739 },
      { id: 4, name: "canvas-kit", total_seconds: 5_220, human_seconds: 3_180, agent_seconds: 2_040, last_active: new Date(Date.now() - 4 * 86_400_000).toISOString(), avg_pesdo_score_permille: 761 },
      { id: 5, name: "papertrail", total_seconds: 3_900, human_seconds: 2_160, agent_seconds: 1_740, last_active: new Date(Date.now() - 7 * 86_400_000).toISOString(), avg_pesdo_score_permille: 698 },
    ]
    insights = { most_used_harness: "Codex", primary_language: "TypeScript", most_active_day: "Today", pesdo_score_permille: 782 }
    snapshot = { last_sync_at: new Date().toISOString(), sync_status: "synced", total_human_seconds: 9_480, total_agent_seconds: 5_520, prompt_count: 42, input_tokens: 128_400, output_tokens: 31_200, subagent_calls: 7, feedback: [{ recorded_at: new Date().toISOString(), feedback: "You supplied concrete constraints and checked outcomes after each meaningful iteration." }] }
  }

  if (!usingDemo && [viewerResult, statsResult, episodesResult, projectsResult].some(result => !result.ok && result.status === 401)) {
    return <section className="state-card"><h1>Sign in to view your dashboard</h1><Link className={buttonVariants()} href="/login?and=%2Fdashboard">Sign in</Link></section>
  }
  if (!me || !stats || !episodes || !projects) {
    return <section className="state-card"><h1>Dashboard unavailable</h1><p>Try again in a moment.</p><Link className={buttonVariants({ variant: "outline" })} href="/dashboard">Try again</Link></section>
  }

  const allEpisodes = episodes ?? []
  const allProjects = projects ?? []
  const totalCreditedSeconds = allEpisodes.reduce((sum, episode) => sum + episode.credited_seconds, 0)
  const recordedHumanSeconds = allEpisodes.reduce((sum, episode) => sum + episode.human_seconds, 0)
  const recordedAgentSeconds = allEpisodes.reduce((sum, episode) => sum + episode.agent_seconds, 0)
  const humanSeconds = snapshot?.total_human_seconds ?? recordedHumanSeconds
  const agentSeconds = snapshot?.total_agent_seconds ?? recordedAgentSeconds
  const recentPromptCount = allEpisodes.reduce((sum, episode) => sum + episode.attempts, 0)
  const inputTokens = snapshot?.input_tokens
  const outputTokens = snapshot?.output_tokens
  const hasTokenTotal = inputTokens != null && outputTokens != null
  const recentTimedActivity = allEpisodes.reduce<ActivitySeconds>((totals, episode) => {
    for (const kind of ["writing", "reading", "waiting"] as const) {
      const seconds = episode.activity_seconds?.[kind]
      if (seconds != null) totals[kind] = (totals[kind] ?? 0) + seconds
    }
    return totals
  }, {})
  const timedActivity = snapshot?.activity_seconds ?? recentTimedActivity
  const feedback = snapshot?.feedback ?? []
  const visibleSessionIds = new Set(allEpisodes.map(episode => episode.id))
  const otherFeedback = feedback.filter(item => !item.episode_id || !visibleSessionIds.has(item.episode_id)).slice(0, 3)
  const activityChart = [...allEpisodes].slice(0, 12).reverse().map((episode) => ({ label: chartLabel(episode.started_at), human: Math.round(episode.human_seconds / 60), agent: Math.round(episode.agent_seconds / 60), pesdo: episode.pesdo_score_permille == null ? null : episode.pesdo_score_permille / 10, recordedAt: formatDate(episode.started_at) }))
  const syncLabel = snapshot?.last_sync_at ? "Synced" : "Waiting for sync"

  return <section className="dashboard">
    <header className="dashboard-heading">
      <h1>Activity</h1>
      {usingDemo && <Badge variant="outline">Demo data</Badge>}
      <Badge title={snapshot?.last_sync_at ? formatDate(snapshot.last_sync_at) : undefined} variant="secondary">{syncLabel}</Badge>
    </header>

    <div className="dashboard-metrics" aria-label="Recent activity summary">
      <Card><CardHeader><CardTitle>Recent tracked time</CardTitle></CardHeader><CardContent><strong>{formatDuration(recordedHumanSeconds + recordedAgentSeconds)}</strong><span>{formatDuration(totalCreditedSeconds)} credited</span></CardContent></Card>
      <Card><CardHeader><CardTitle>Hacker Score</CardTitle></CardHeader><CardContent><strong>{stats.mean_pesdo == null ? "—" : `${stats.mean_pesdo / 10}%`}</strong></CardContent></Card>
      <Card><CardHeader><CardTitle>Recent prompts</CardTitle></CardHeader><CardContent><strong>{recentPromptCount.toLocaleString()}</strong></CardContent></Card>
      <Card><CardHeader><CardTitle>Model tokens</CardTitle></CardHeader><CardContent><strong>{hasTokenTotal ? formatTokens(inputTokens + outputTokens) : "—"}</strong>{hasTokenTotal && <span>{formatTokens(inputTokens)} in · {formatTokens(outputTokens)} out</span>}</CardContent></Card>
    </div>

    <div className="dashboard-grid">
      <Card className="overview-chart">
        <CardHeader><CardTitle>Activity trend</CardTitle></CardHeader>
        <CardContent>{activityChart.length ? <ActivityOverviewChart data={activityChart} /> : <p className="empty">No sessions yet.</p>}</CardContent>
      </Card>
      <ActivityTimePie totals={timedActivity} agentSeconds={agentSeconds} title="Time breakdown" emptyMessage="Start a writing, reading, or waiting timer with hackai activity. Completed timers appear here after sync." />
    </div>

    <div className="dashboard-grid">
      <section className="dashboard-section" aria-labelledby="recent-heading">
        <div className="section-heading"><div><h2 id="recent-heading">Recent sessions</h2></div><a href="/struggles">All sessions</a></div>
        {allEpisodes.length === 0 ? <p className="empty">No sessions yet.</p> :
          [...groupSessions(allEpisodes).entries()].map(([day, harnesses]) => <section key={day} className="mt-4 space-y-2">
            <h3 className="text-sm font-semibold"><time dateTime={day}>{day}</time></h3>
            {[...harnesses.entries()].map(([harness, sessions]) => <details key={harness} className="rounded-lg border px-3" open={day === allEpisodes[0].started_at.slice(0, 10)}>
              <summary className="cursor-pointer py-2 text-sm"><span className="capitalize">{harness.replaceAll("-", " ")}</span> · {sessions.length} {sessions.length === 1 ? "session" : "sessions"}</summary>
              <div className="activity-list">{sessions.map(episode => <div key={episode.id}><Link href={`/struggles/${encodeURIComponent(episode.id)}`} className="activity-row">
                <div><b>{episode.session_titles?.length ? episode.session_titles.join(" · ") : episode.project_name ? `${episode.project_name} · Session ${episode.id}` : `Session ${episode.id}`}</b><span>{formatDate(episode.started_at)} · {formatDuration(episode.credited_seconds)} credited · {episode.attempts} prompts</span></div>
                <Badge variant="secondary">{episode.resolved ? "Resolved" : "Review next"}</Badge>
              </Link>
                {feedback.filter(item => item.episode_id === episode.id).map((item, index) => <article key={index} className="mb-2 rounded-md bg-muted p-3 text-sm">
                  <div className="mb-1 text-xs text-muted-foreground">{formatDate(item.recorded_at)}{item.annotation_label && <span className="ml-2 capitalize">{item.annotation_label}</span>}</div>
                  <p>{item.feedback}</p>
                </article>)}
              </div>)}</div>
            </details>)}
          </section>)}
      </section>
      <aside className="dashboard-section workflow-panel" aria-labelledby="workflow-heading">
        <div className="section-heading"><h2 id="workflow-heading">Details</h2></div>
        <dl className="signal-list">
          <div><dt>Human activity</dt><dd>{formatDuration(humanSeconds)}</dd></div>
          <div><dt title="Prompt submissions captured by harness hooks">Prompts captured</dt><dd>{snapshot?.prompt_count?.toLocaleString() ?? "—"}</dd></div>
          <div><dt title="Average classifier estimate across captured prompts">Prompt slop score</dt><dd>{snapshot?.prompt_slop_permille == null ? "—" : `${(snapshot.prompt_slop_permille / 10).toFixed(1)}%`}</dd></div>
          <div><dt>Subagent calls</dt><dd>{snapshot?.subagent_calls?.toLocaleString() ?? "—"}</dd></div>
          {insights?.most_used_harness && <div><dt>Top harness</dt><dd>{insights.most_used_harness}</dd></div>}
        </dl>
      </aside>
    </div>

    <section className="dashboard-section projects-section" aria-labelledby="projects-heading">
      <div className="section-heading"><div><h2 id="projects-heading">Projects</h2></div><a href="/projects">All projects</a></div>
      {allProjects.length === 0 ? <p className="empty">Your projects will appear here after the tracker syncs activity.</p> : <div className="dashboard-project-list">{allProjects.slice(0, 4).map((project) => <Link href={`/projects/${project.id}`} key={project.id}><span><b>{project.name}</b><small>{project.last_active ? `Last active ${formatDate(project.last_active)}` : "No activity timestamp yet"}</small></span><strong>{project.avg_pesdo_score_permille == null ? formatDuration(project.total_seconds) : `Hacker Score ${project.avg_pesdo_score_permille / 10}%`}</strong></Link>)}</div>}
    </section>

    {otherFeedback.length > 0 && <section className="dashboard-section feedback-section" aria-labelledby="feedback-heading"><div className="section-heading"><div><h2 id="feedback-heading">Agent feedback</h2></div></div><div className="feedback-list">{otherFeedback.map((item, index) => <article key={`${item.recorded_at}-${index}`}><time>{formatDate(item.recorded_at)}</time>{item.annotation_label && <span className="ml-2 rounded-full border px-2 py-0.5 text-xs capitalize">{item.annotation_label}</span>}<p>{item.feedback}</p></article>)}</div></section>}
    <CoachSummary coach={coach} />
    {me.profile_public && <Card className="mt-3">
      <CardHeader><CardTitle>Share your stats</CardTitle></CardHeader>
      <CardContent className="flex flex-wrap items-center gap-2">
        <Link className={buttonVariants({ variant: "outline", size: "sm" })} href={`/profile/${encodeURIComponent(me.username)}`}>Public profile</Link>
        <GitHubStatsButtons username={me.username} />
      </CardContent>
    </Card>}
  </section>
}
