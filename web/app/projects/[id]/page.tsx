import { getJson, isDemoModeEnabled } from "@/app/lib/api"
import { Badge } from "@/components/ui/badge"
import { buttonVariants } from "@/components/ui/button"
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card"
import { PesdoChart } from "@/components/pesdo-chart"
import { ProjectSettings } from "@/components/project-settings"
import { Separator } from "@/components/ui/separator"
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@/components/ui/table"
import { cn } from "@/lib/utils"
import Link from "next/link"
import { notFound } from "next/navigation"
import { Suspense } from "react"
import { LocalizedDateTime } from "@/components/localized-date-time"

interface ProjectDetail {
  private?: boolean
  stats_shared?: boolean | null
  ysws_program?: string | null
  ysws_program_id?: number | null
  ysws_review_opt_in?: boolean
  harnesses?: string[]
  id: string
  name: string
  total_seconds: number
  human_seconds: number
  agent_seconds: number
  last_active: string | null
  episodes: number
  rollups: { day: string; total_seconds: number; human_seconds: number; agent_seconds: number }[]
  git_url: string | null
}

interface EpisodeSummary {
  id: string
  started_at: string
  ended_at: string
  duration: number
  human_seconds: number
  agent_seconds: number
  credited_seconds: number
  credit_source?: string
  pre_init_review_status?: "not_applicable" | "pending" | "approved" | "rejected"
  pending_review_seconds?: number
  resolved: boolean
  attempts: number
  pesdo_score_permille: number | null
}

function formatDuration(seconds: number): string {
  const h = Math.floor(seconds / 3600)
  const m = Math.floor((seconds % 3600) / 60)
  return h > 0 ? `${h}h ${m}m` : `${m}m`
}

function scoreDelta(current: number, previous: number | undefined): string {
  if (previous == null) return "First score"
  const delta = current - previous
  return delta === 0 ? "No change" : `${delta > 0 ? "+" : ""}${delta / 10} pp`
}

function PesdoHistory({ episodes }: { episodes: EpisodeSummary[] }) {
  const points = [...episodes].reverse().filter((episode): episode is EpisodeSummary & { pesdo_score_permille: number } => episode.pesdo_score_permille != null)
  if (points.length === 0) return <Card><CardHeader><CardTitle>Hacker Score</CardTitle><CardDescription>A score trend will appear after this project has scored episodes.</CardDescription></CardHeader></Card>

  const chartData = points.map((point, index) => ({
    episode: `#${index + 1}`,
    score: point.pesdo_score_permille / 10,
    recordedAt: point.started_at,
  }))
  const latest = points.at(-1)?.pesdo_score_permille ?? 0
  const previous = points.at(-2)?.pesdo_score_permille
  const average = Math.round(points.reduce((total, point) => total + point.pesdo_score_permille, 0) / points.length)

  return <Card className="pesdo-history" aria-labelledby="project-pesdo-heading">
    <CardHeader><div><CardTitle id="project-pesdo-heading">Project Hacker Score</CardTitle></div><div className="score-readout"><strong>{average / 10}%</strong><Badge variant="outline">Latest {latest / 10}% · {scoreDelta(latest, previous)}</Badge></div></CardHeader>
    <CardContent><PesdoChart data={chartData} />
    <div className="score-direction"><span>Earlier</span><span>Latest episode</span></div></CardContent>
  </Card>
}

interface HackatimeTime {
  status: "ok" | "checking" | "private" | "not_found" | "no_slack_id" | "banned" | "unavailable"
  total_seconds: number
  credited_seconds: number
  pending_review_seconds: number
}

const hackatimeProblems: Record<string, string> = {
  checking: "Checking Hackatime. Reload in a minute.",
  private: "Turn on public stats in Hackatime settings to count this time.",
  not_found: "No Hackatime account matches this Slack ID.",
  no_slack_id: "This account has no Slack ID to look up.",
  banned: "Hackatime banned this account, so its time does not count.",
}

async function HackatimeCard({ id }: { id: string }) {
  const time = await getJson<HackatimeTime>(`/api/v1/projects/${encodeURIComponent(id)}/hackatime`)
  const problem = time?.status === "ok" ? null : hackatimeProblems[time?.status ?? ""] ?? "Hackatime could not be reached."
  const pending = time?.pending_review_seconds ? `, ${formatDuration(time.pending_review_seconds)} pending review` : ""
  return <Card><CardHeader><CardDescription>Hackatime</CardDescription><CardTitle>{time?.total_seconds || !problem ? formatDuration(time?.total_seconds ?? 0) : "—"}</CardTitle></CardHeader><CardContent>{problem ?? `${formatDuration(time?.credited_seconds ?? 0)} credited${pending}. Overlap with sessions and AI coding is left out.`}</CardContent></Card>
}

export default async function ProjectPage({ params }: { params: Promise<{ id: string }> }) {
  const { id } = await params
  let [project, episodes, me] = await Promise.all([
    getJson<ProjectDetail>(`/api/v1/projects/${encodeURIComponent(id)}/detail`),
    getJson<EpisodeSummary[]>(`/api/v1/projects/${encodeURIComponent(id)}/episodes`),
    getJson<{ is_admin?: boolean; is_ultra_admin?: boolean }>("/api/v1/me"),
  ])

  if ((await isDemoModeEnabled()) && !project) {
    project = { id, name: "ironbind", total_seconds: 14_460, human_seconds: 8_640, agent_seconds: 5_820, last_active: new Date().toISOString(), episodes: 4, git_url: "https://github.com/hackclub/ironbind", rollups: [{ day: "2026-11-22", total_seconds: 3_840, human_seconds: 2_520, agent_seconds: 1_320 }, { day: "2026-11-24", total_seconds: 4_920, human_seconds: 2_760, agent_seconds: 2_160 }, { day: "2026-11-25", total_seconds: 5_700, human_seconds: 3_360, agent_seconds: 2_340 }] }
    episodes = [
      { id: "preview-4", started_at: "2026-11-25T13:30:00Z", ended_at: "2026-11-25T14:50:00Z", duration: 4_800, human_seconds: 2_820, agent_seconds: 1_980, credited_seconds: 2_820, resolved: true, attempts: 2, pesdo_score_permille: 824 },
      { id: "preview-3", started_at: "2026-11-24T10:20:00Z", ended_at: "2026-11-24T11:45:00Z", duration: 5_100, human_seconds: 2_760, agent_seconds: 2_340, credited_seconds: 2_760, resolved: true, attempts: 3, pesdo_score_permille: 771 },
      { id: "preview-2", started_at: "2026-11-22T12:10:00Z", ended_at: "2026-11-22T13:20:00Z", duration: 4_200, human_seconds: 2_520, agent_seconds: 1_680, credited_seconds: 2_520, resolved: false, attempts: 2, pesdo_score_permille: 694 },
      { id: "preview-1", started_at: "2026-11-21T10:30:00Z", ended_at: "2026-11-21T11:15:00Z", duration: 2_700, human_seconds: 540, agent_seconds: 2_160, credited_seconds: 540, resolved: true, attempts: 1, pesdo_score_permille: 736 },
    ]
  }

  if (!project) notFound()
  const recordedEpisodes = episodes ?? []
  const adminView = Boolean(me?.is_admin || me?.is_ultra_admin)
  const recordedSeconds = project.human_seconds + project.agent_seconds
  const humanPct = recordedSeconds > 0 ? Math.round((project.human_seconds / recordedSeconds) * 100) : 0
  const agentPct = recordedSeconds > 0 ? 100 - humanPct : 0

  return <section className="project-detail">
    <Link href="/projects" className={cn(buttonVariants({ variant: "ghost", size: "sm" }), "project-back")}>← Projects</Link>
    <header className="project-header"><div><h1>{project.name}</h1><p>{project.episodes} sessions · Last active {project.last_active ? <LocalizedDateTime value={project.last_active} /> : "—"}</p>{!!project.harnesses?.length && <div className="mt-2 flex flex-wrap gap-1" aria-label="Harnesses used">{project.harnesses.map((harness) => <Badge key={harness} variant="outline">{harness}</Badge>)}</div>}</div><div className="project-header-actions">{adminView ? <Badge variant="outline">Read-only admin view</Badge> : <ProjectSettings projectId={project.id} initialName={project.name} initialGitUrl={project.git_url} initialStatsShared={project.stats_shared ?? null} yswsProgram={project.ysws_program} initialYswsProgramId={project.ysws_program_id ?? null} initialYswsOptIn={project.ysws_review_opt_in} />}<strong>{formatDuration(recordedSeconds)}<small> recorded · {formatDuration(project.total_seconds)} credited</small></strong></div></header>
    <PesdoHistory episodes={recordedEpisodes} />
    <div className="project-stats" aria-label="Project activity summary"><Card><CardHeader><CardDescription>Human time</CardDescription><CardTitle>{formatDuration(project.human_seconds)}</CardTitle></CardHeader><CardContent>{humanPct}% of recorded time</CardContent></Card><Card><CardHeader><CardDescription>Agent time</CardDescription><CardTitle>{formatDuration(project.agent_seconds)}</CardTitle></CardHeader><CardContent>{agentPct}% of recorded time</CardContent></Card><Card><CardHeader><CardDescription>Sessions</CardDescription><CardTitle>{project.episodes}</CardTitle></CardHeader><CardContent>{recordedEpisodes.filter((episode) => episode.resolved && episode.credit_source !== "hackatime").length} resolved</CardContent></Card><Suspense fallback={<Card><CardHeader><CardDescription>Hackatime</CardDescription><CardTitle>…</CardTitle></CardHeader></Card>}><HackatimeCard id={id} /></Suspense></div>
    <Separator />
    <Card className="project-section" aria-labelledby="session-heading"><CardHeader><CardTitle id="session-heading">Sessions</CardTitle></CardHeader><CardContent>{recordedEpisodes.length ? <div className="episode-list">{recordedEpisodes.map((episode, index) => { const older = recordedEpisodes[index + 1]?.pesdo_score_permille ?? undefined; const pendingReview = episode.pre_init_review_status === "pending"; return <article key={episode.id}><div><Badge variant={pendingReview ? "outline" : episode.resolved ? "secondary" : "outline"} className={pendingReview ? "pending-review-badge" : ""}>{pendingReview ? "Needs authenticity review" : episode.credit_source === "hackatime" ? "Hackatime" : episode.resolved ? "Resolved" : "Needs review"}</Badge><span><LocalizedDateTime value={episode.started_at} display="date" />{episode.credit_source === "hackatime" ? " · Hackatime" : ` · ${episode.attempts} pass${episode.attempts === 1 ? "" : "es"}`}</span></div><div><b>{formatDuration(episode.human_seconds + episode.agent_seconds)} recorded</b>{pendingReview ? <span className="pending-review-label">{formatDuration(Math.min(episode.pending_review_seconds ?? 0, episode.human_seconds))} pending admin review</span> : <span>{formatDuration(episode.credited_seconds)} credited</span>}<span>{episode.pesdo_score_permille == null ? "Not scored" : `${episode.pesdo_score_permille / 10}% · ${scoreDelta(episode.pesdo_score_permille, older)}`}</span></div></article> })}</div> : <p className="empty">No sessions recorded for this project.</p>}</CardContent></Card>
    {project.rollups.length > 0 && <Card className="project-section" aria-labelledby="rollups-heading"><CardHeader><CardTitle id="rollups-heading">Daily activity</CardTitle><CardDescription>Recorded time combines estimated human activity and agent runtime. Credited time is calculated separately.</CardDescription></CardHeader><CardContent><Table><TableHeader><TableRow><TableHead>Day</TableHead><TableHead>Recorded</TableHead><TableHead>Human</TableHead><TableHead>Agent</TableHead><TableHead>Credited</TableHead></TableRow></TableHeader><TableBody>{project.rollups.map((rollup) => <TableRow key={rollup.day}><TableCell>{rollup.day}</TableCell><TableCell>{formatDuration(rollup.human_seconds + rollup.agent_seconds)}</TableCell><TableCell>{formatDuration(rollup.human_seconds)}</TableCell><TableCell>{formatDuration(rollup.agent_seconds)}</TableCell><TableCell>{formatDuration(rollup.total_seconds)}</TableCell></TableRow>)}</TableBody></Table></CardContent></Card>}
  </section>
}
