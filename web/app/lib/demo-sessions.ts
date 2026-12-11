import type { DashboardUsage } from "@/app/lib/dashboard-usage"

export interface DemoSession {
  id: string
  title: string
  project: string
  harness: string
  language: string
  score: number
  delta: number | null
  humanSeconds: number
  agentSeconds: number
  creditedSeconds: number
  pendingReviewSeconds: number
  attempts: number
  resolved: boolean
  startedAt: string
  endedAt: string
}

const examples = [
  { title: "Add session-aware activity view", project: "hackai", harness: "Codex", language: "TypeScript", score: 824, delta: 53, humanSeconds: 1260, agentSeconds: 720, creditedSeconds: 1980, attempts: 2, resolved: true, hoursAgo: 0.25 },
  { title: "Recover from parser regression", project: "ferrite", harness: "Claude Code", language: "Rust", score: 771, delta: 12, humanSeconds: 840, agentSeconds: 960, creditedSeconds: 1800, attempts: 3, resolved: true, hoursAgo: 24 },
  { title: "Design upload retries", project: "hackai", harness: "OpenCode", language: "Rust", score: 694, delta: -34, humanSeconds: 1800, agentSeconds: 1080, creditedSeconds: 2880, attempts: 2, resolved: false, hoursAgo: 72 },
  { title: "Build session history", project: "ironbind", harness: "Cursor", language: "TypeScript", score: 736, delta: 21, humanSeconds: 1260, agentSeconds: 1380, creditedSeconds: 2640, attempts: 4, resolved: true, hoursAgo: 120 },
  { title: "Document API behavior", project: "relay", harness: "Codex", language: "Python", score: 748, delta: null, humanSeconds: 2040, agentSeconds: 900, creditedSeconds: 2940, attempts: 1, resolved: true, hoursAgo: 168 },
]

export function getDemoSessions(now = Date.now()): DemoSession[] {
  return examples.map((example, index) => {
    const endedAt = new Date(now - example.hoursAgo * 3_600_000)
    const startedAt = new Date(endedAt.getTime() - (example.humanSeconds + example.agentSeconds) * 1000)
    const pendingReviewSeconds = example.project === "ferrite" ? example.humanSeconds : 0
    return { ...example, pendingReviewSeconds, creditedSeconds: example.humanSeconds - pendingReviewSeconds, id: `preview-${index + 1}`, startedAt: startedAt.toISOString(), endedAt: endedAt.toISOString() }
  })
}

export function getDemoSession(id: string) {
  return getDemoSessions().find(session => session.id === id)
}

export function getDemoUsage(fromMs: number | null, toMs: number | null, now = Date.now()): DashboardUsage {
  const sessions = getDemoSessions(now).filter(session => {
    const startedAt = new Date(session.startedAt).getTime()
    return (fromMs == null || startedAt >= fromMs) && (toMs == null || startedAt < toMs)
  })
  const harnessMap = new Map<string, { seconds: number; sessions: number }>()
  const projectMap = new Map<string, { seconds: number; sessions: number; weightedScore: number; scoreWeight: number; languages: Map<string, number> }>()
  const languageTotals = new Map<string, number>()
  const dayMap = new Map<string, { human: number; agent: number; credited: number; pending: number }>()
  const hourMap = new Map<number, number>()
  for (const session of sessions) {
    const harness = harnessMap.get(session.harness) ?? { seconds: 0, sessions: 0 }
    harness.seconds += session.creditedSeconds
    harness.sessions += 1
    harnessMap.set(session.harness, harness)
    const project = projectMap.get(session.project) ?? { seconds: 0, sessions: 0, weightedScore: 0, scoreWeight: 0, languages: new Map<string, number>() }
    project.seconds += session.creditedSeconds
    project.sessions += 1
    project.weightedScore += session.score * Math.max(session.attempts, 1)
    project.scoreWeight += Math.max(session.attempts, 1)
    project.languages.set(session.language, (project.languages.get(session.language) ?? 0) + 1)
    projectMap.set(session.project, project)
    languageTotals.set(session.language, (languageTotals.get(session.language) ?? 0) + 1)
    const startedAt = new Date(session.startedAt)
    const day = localDate(startedAt.getTime())
    const totals = dayMap.get(day) ?? { human: 0, agent: 0, credited: 0, pending: 0 }
    totals.human += session.humanSeconds
    totals.agent += session.agentSeconds
    totals.credited += session.creditedSeconds
    totals.pending += session.pendingReviewSeconds
    dayMap.set(day, totals)
    if (day === localDate(now)) {
      const hour = startedAt.getHours()
      hourMap.set(hour, (hourMap.get(hour) ?? 0) + Math.max(1, Math.round(session.humanSeconds / 60)))
    }
  }
  const rankedLanguages = [...languageTotals].sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0]))
  const projects = [...projectMap.entries()].map(([name, project], index) => {
    const languages = [...project.languages.keys()]
    return {
      id: index + 1,
      name,
      credited_seconds: project.seconds,
      session_count: project.sessions,
      hacker_score_permille: Math.round(project.weightedScore / project.scoreWeight),
      main_language: languages[0] ?? null,
      auxiliary_languages: languages.slice(1, 4),
    }
  }).sort((a, b) => b.credited_seconds - a.credited_seconds || a.name.localeCompare(b.name))
  const comparisonSessions = getDemoSessions(now)
    .sort((a, b) => b.startedAt.localeCompare(a.startedAt))
    .slice(0, 2)
    .map(session => ({
      id: session.id,
      title: session.title,
      harness: session.harness,
      started_at: session.startedAt,
      human_seconds: session.humanSeconds,
      credited_seconds: session.creditedSeconds,
      attempts: session.attempts,
      resolved: session.resolved,
      hacker_score_permille: session.score,
    }))
  return {
    human_seconds: sessions.reduce((sum, session) => sum + session.humanSeconds, 0),
    agent_seconds: sessions.reduce((sum, session) => sum + session.agentSeconds, 0),
    credited_seconds: sessions.reduce((sum, session) => sum + session.creditedSeconds, 0),
    pending_review_seconds: sessions.reduce((sum, session) => sum + session.pendingReviewSeconds, 0),
    session_count: sessions.length,
    prompt_count: sessions.reduce((sum, session) => sum + session.attempts, 0),
    hacker_score_permille: sessions.length ? Math.round(sessions.reduce((sum, session) => sum + session.score * Math.max(session.attempts, 1), 0) / sessions.reduce((sum, session) => sum + Math.max(session.attempts, 1), 0)) : null,
    main_language: rankedLanguages[0]?.[0] ?? null,
    auxiliary_languages: rankedLanguages.slice(1, 4).map(([language]) => language),
    days: [...dayMap.entries()].map(([day, totals]) => ({ day, human_seconds: totals.human, agent_seconds: totals.agent, credited_seconds: totals.credited, pending_review_seconds: totals.pending })).sort((a, b) => a.day.localeCompare(b.day)),
    hours: Array.from({ length: 24 }, (_, hour) => ({ hour: `${String(hour).padStart(2, "0")}:00`, active_minutes: hourMap.get(hour) ?? 0 })),
    sessions: sessions.map(session => ({
      id: session.id,
      project: session.project,
      title: session.title,
      harness: session.harness,
      started_at: session.startedAt,
      human_seconds: session.humanSeconds,
      agent_seconds: session.agentSeconds,
      credited_seconds: session.creditedSeconds,
      pending_review_seconds: session.pendingReviewSeconds,
      hacker_score_permille: session.score,
    })).sort((a, b) => a.started_at.localeCompare(b.started_at)),
    harnesses: [...harnessMap.entries()].map(([harness, totals]) => ({ harness, credited_seconds: totals.seconds, session_count: totals.sessions })).sort((a, b) => b.credited_seconds - a.credited_seconds || a.harness.localeCompare(b.harness)),
    projects,
    comparison: { latest: comparisonSessions[0] ?? null, previous: comparisonSessions[1] ?? null },
  }
}

function localDate(timestamp: number) {
  const date = new Date(timestamp)
  return `${date.getFullYear()}-${String(date.getMonth() + 1).padStart(2, "0")}-${String(date.getDate()).padStart(2, "0")}`
}
