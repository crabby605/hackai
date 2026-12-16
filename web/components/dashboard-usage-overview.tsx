"use client"

import { useEffect, useId, useState } from "react"
import { FolderCode } from "lucide-react"
import { LoadingIndicator } from "material/react"
import "material/styles/loading-indicator"
import { getDemoUsage } from "@/app/lib/demo-sessions"
import type { DashboardUsage } from "@/app/lib/dashboard-usage"
import { DASHBOARD_SYNC_EVENT } from "@/components/dashboard-live-updates"
import { TechnologyMark } from "@/components/technology-mark"
import { ChartContainer, type ChartConfig } from "@/components/ui/chart"
import { Bar, BarChart, CartesianGrid, Tooltip, XAxis, YAxis } from "recharts"
import { parseTimestamp } from "@/lib/local-time"
import { useHydrated } from "@/lib/use-hydrated"

type Range = "7d" | "30d" | "today" | "all" | "custom"
type UsageSnapshot = { usage: DashboardUsage; partial: boolean }
const harnessColors: Record<string, string> = { "claude code": "#d97757", codex: "#8b75e5", "gemini cli": "#4285f4", opencode: "#9ca3af", cursor: "#22c55e", windsurf: "#38bdf8", aider: "#f59e0b" }
const usageTrendConfig = {
  credited: { label: "Human credit" },
  agent: { label: "Agent runtime estimate" },
} satisfies ChartConfig
const colorFor = (name: string) => harnessColors[name.toLowerCase()] ?? "#a3a3a3"
const duration = (seconds: number) => {
  const mins = Math.floor(Math.max(0, seconds) / 60)
  return mins >= 60 ? `${Math.floor(mins / 60)}h ${mins % 60}m` : `${mins}m`
}
const localDay = (date: Date) => `${date.getFullYear()}-${String(date.getMonth() + 1).padStart(2, "0")}-${String(date.getDate()).padStart(2, "0")}`

function bounds(range: Range, customDays: number) {
  if (range === "all") return { from: null, to: null }
  const now = new Date()
  const end = new Date(now.getFullYear(), now.getMonth(), now.getDate() + 1).getTime()
  const days = range === "today" ? 1 : range === "30d" ? 30 : range === "custom" ? customDays : 7
  return { from: new Date(now.getFullYear(), now.getMonth(), now.getDate() + 1 - days).getTime(), to: end }
}

export function DashboardUsageOverview({ initial, initialPartial = false, demo = false, syncLabel, targetUserId }: { initial: DashboardUsage; initialPartial?: boolean; demo?: boolean; syncLabel: string; targetUserId?: number }) {
  const chartId = useId()
  const [selectedRange, setSelectedRange] = useState<Range>("7d")
  const [customDays, setCustomDays] = useState(21)
  const [snapshot, setSnapshot] = useState<UsageSnapshot>(() => ({
    usage: initial,
    partial: initialPartial,
  }))
  const rangeBounds = bounds(selectedRange, customDays)
  const usage = demo ? getDemoUsage(rangeBounds.from, rangeBounds.to) : snapshot.usage
  const range = selectedRange
  const partial = demo ? false : snapshot.partial
  const [loading, setLoading] = useState(false)
  const [error, setError] = useState(false)
  useEffect(() => {
    if (demo) return

    let request: AbortController | undefined
    const refreshUsage = async () => {
      request?.abort()
      const controller = new AbortController()
      request = controller
      const selected = bounds(selectedRange, customDays)
      const params = new URLSearchParams({ timezone_offset_minutes: String(new Date().getTimezoneOffset()) })
      if (targetUserId != null) params.set("user_id", String(targetUserId))
      if (selected.from != null && selected.to != null) {
        params.set("from_ms", String(selected.from))
        params.set("to_ms", String(selected.to))
      }
      setLoading(true)
      setError(false)
      try {
        const response = await fetch(`/api/v1/dashboard/usage?${params}`, {
          credentials: "include",
          cache: "no-store",
          signal: controller.signal,
        })
        if (!response.ok) throw new Error("Unable to load dashboard activity")
        const next: DashboardUsage = await response.json()
        if (!controller.signal.aborted) setSnapshot({ usage: next, partial: false })
      } catch {
        if (!controller.signal.aborted) setError(true)
      } finally {
        if (!controller.signal.aborted) setLoading(false)
      }
    }

    void refreshUsage()
    window.addEventListener(DASHBOARD_SYNC_EVENT, refreshUsage)
    return () => {
      request?.abort()
      window.removeEventListener(DASHBOARD_SYNC_EVENT, refreshUsage)
    }
  }, [customDays, demo, selectedRange, targetUserId])
  const hydrated = useHydrated()
  const latest = usage.comparison.latest
  const previous = usage.comparison.previous
  const chartData = (() => {
    if (range === "today") {
      return (usage.hours ?? []).map(hour => ({
        id: hour.hour,
        label: hour.hour,
        human: hour.active_minutes,
        agent: 0,
        credited: hour.active_minutes,
        pendingReview: 0,
        harness: "All harnesses",
        harnessColor: "#e7e2d8",
        today: true,
      }))
    }
    const sessions = usage.sessions ?? []
    const hasDailyRollups = (usage.days?.length ?? 0) > 0
    const byDay = new Map((usage.days ?? []).map(day => [day.day, day]))
    if (!hasDailyRollups) for (const session of sessions) {
      const date = parseTimestamp(session.started_at)
      if (Number.isNaN(date.getTime())) continue
      const key = localDay(date)
      const existing = byDay.get(key)
      const credited = Math.min(session.credited_seconds, session.human_seconds)
      byDay.set(key, {
        day: key,
        human_seconds: (existing?.human_seconds ?? 0) + session.human_seconds,
        agent_seconds: (existing?.agent_seconds ?? 0) + session.agent_seconds,
        credited_seconds: (existing?.credited_seconds ?? 0) + credited,
        pending_review_seconds: (existing?.pending_review_seconds ?? 0) + Math.min(session.pending_review_seconds ?? 0, session.human_seconds),
      })
    }
    const latestLocalDay = localDay(new Date())
    const recentStart = new Date(`${latestLocalDay}T12:00:00`)
    recentStart.setDate(recentStart.getDate() - 29)
    const firstDay = range === "all"
      ? localDay(recentStart)
      : rangeBounds.from == null
        ? (usage.days ?? []).at(0)?.day ?? sessions.map(session => localDay(parseTimestamp(session.started_at))).sort()[0]
        : localDay(new Date(rangeBounds.from))
    const lastDay = range === "all"
      ? latestLocalDay
      : rangeBounds.to == null
        ? (usage.days ?? []).at(-1)?.day ?? sessions.map(session => localDay(parseTimestamp(session.started_at))).sort().at(-1)
        : localDay(new Date(rangeBounds.to - 1))
    if (!firstDay || !lastDay) return []
    const start = new Date(`${firstDay}T12:00:00`)
    const end = new Date(`${lastDay}T12:00:00`)
    const daily = []
    for (const date = new Date(start); date <= end; date.setDate(date.getDate() + 1)) {
      const day = localDay(date)
      const totals = byDay.get(day)
      daily.push({
        id: day,
        label: date.toLocaleDateString(undefined, { month: "short", day: "numeric", ...(date.getFullYear() === new Date().getFullYear() ? {} : { year: "2-digit" }) }),
        human: Math.min(totals?.credited_seconds ?? 0, totals?.human_seconds ?? 0) / 60,
        agent: (totals?.agent_seconds ?? 0) / 60,
        credited: Math.min(totals?.credited_seconds ?? 0, totals?.human_seconds ?? 0) / 60,
        pendingReview: (totals?.pending_review_seconds ?? 0) / 60,
        harness: "All harnesses",
        harnessColor: "#e7e2d8",
        today: false,
      })
    }
    if (daily.length <= 60) return daily
    const weeks = new Map<string, typeof daily[number]>()
    for (const point of daily) {
      const date = new Date(`${point.id}T12:00:00`)
      date.setDate(date.getDate() - ((date.getDay() + 6) % 7))
      const week = localDay(date)
      const existing = weeks.get(week)
      if (existing) {
        existing.human += point.human
        existing.credited += point.credited
        existing.agent += point.agent
        existing.pendingReview += point.pendingReview
      } else weeks.set(week, { ...point, id: week, label: date.toLocaleDateString(undefined, { month: "short", day: "numeric", ...(date.getFullYear() === new Date().getFullYear() ? {} : { year: "2-digit" }) }) })
    }
    return [...weeks.values()]
  })()
  const ActivityHeading = targetUserId == null ? "h1" : "h2"
  const peakActivity = chartData.reduce<(typeof chartData)[number] | null>((peak, point) => point.human > 0 && (!peak || point.human > peak.human) ? point : peak, null)
  const hasChartActivity = chartData.some(point => point.human > 0 || point.agent > 0 || point.pendingReview > 0)
  const dateLabel = (value: number) => {
    const date = new Date(value)
    const options: Intl.DateTimeFormatOptions = { month: "short", day: "numeric" }
    if (date.getFullYear() !== new Date().getFullYear()) options.year = "numeric"
    return new Intl.DateTimeFormat(undefined, options).format(date)
  }
  const rangeLabel = !hydrated ? "" : rangeBounds.from != null && rangeBounds.to != null
    ? `${dateLabel(rangeBounds.from)} – ${dateLabel(rangeBounds.to - 1)}`
    : "All recorded time"
  const better: string[] = []
  const worse: string[] = []
  if (latest && previous) {
    if (latest.resolved && !previous.resolved) better.push("This session reached a resolved outcome; the previous one did not.")
    if (!latest.resolved && previous.resolved) worse.push("This session is still unresolved; the previous one was resolved.")
    if (latest.hacker_score_permille != null && previous.hacker_score_permille != null) {
      const delta = latest.hacker_score_permille - previous.hacker_score_permille
      if (delta > 0) better.push(`Hacker Score increased ${delta / 10} percentage points.`)
      if (delta < 0) worse.push(`Hacker Score decreased ${Math.abs(delta) / 10} percentage points.`)
    }
  }
  const tabs: [Range, string][] = [["7d", "7 days"], ["30d", "30 days"], ["today", "Today"], ["all", "All time"]]

  return <div className="dashboard-usage" data-range={range} aria-busy={loading}>
    <section className="usage-hero" aria-labelledby="usage-title">
      <header className="usage-heading">
        <div><div className="usage-heading-status">{demo && <span>Demo data</span>}<span>{loading ? "Updating" : error ? "Couldn’t refresh. Showing the last update." : syncLabel}</span></div><ActivityHeading id="usage-title">Activity</ActivityHeading><p>{partial ? "Recent sessions · partial data" : rangeLabel} · {usage.session_count} {usage.session_count === 1 ? "session" : "sessions"}</p>
          {(usage.main_language || usage.auxiliary_languages.length > 0) && <div className="usage-language-identity" aria-label="Languages used in this range">
            {usage.main_language && <span><TechnologyMark kind="language" value={usage.main_language} className="size-4"/>{usage.main_language}</span>}
            {usage.auxiliary_languages.map(language => <span key={language}><TechnologyMark kind="language" value={language} className="size-4"/>{language}</span>)}
          </div>}
        </div>
        <div className="usage-ranges" role="group" aria-label="Activity date range">
          {tabs.map(([value, label]) => <button key={value} type="button" aria-pressed={selectedRange === value} onClick={() => setSelectedRange(value)}>{label}</button>)}
          <button type="button" aria-pressed={selectedRange === "custom"} onClick={() => setSelectedRange("custom")}>Custom</button>
        </div>
      </header>
      {selectedRange === "custom" && <label className="usage-slider">Range · {customDays} days<input type="range" min="1" max="366" value={customDays} onChange={event => setCustomDays(Number(event.target.value))} /></label>}
      <div className="usage-summary">
        <div className="usage-chart-copy"><span>{range === "today" ? "Human time credited today" : "Human time credited"}</span><strong>{duration(usage.credited_seconds)}</strong><p>{duration(usage.human_seconds)} human activity · {duration(usage.agent_seconds)} agent runtime estimate (not credited)</p></div>
        <div className="usage-chart" data-updating={loading} aria-label={range === "today" ? "Active heartbeat minutes by hour" : "Credited human time, imported time pending review, and estimated agent runtime over time"}>
          {loading && <div className="usage-chart-progress">
            <LoadingIndicator ariaLabel="Updating activity chart" />
          </div>}
          {(hasChartActivity || (range === "today" && chartData.length > 0)) ? <>
            <div className="usage-chart-heading"><span>{range === "today" ? "Active minutes by hour" : range === "all" ? "You vs. agent · last 30 days" : "You vs. agent"}</span>{range === "today" && peakActivity && <span>Peak · {peakActivity.label}</span>}</div>
            <ChartContainer config={usageTrendConfig} className="h-full w-full min-h-0"><BarChart key={`${range}-${rangeBounds.from}-${rangeBounds.to}`} accessibilityLayer data={chartData} barGap={4} margin={{ top: 10, right: 12, bottom: 0, left: 4 }}>
              <defs>
                <pattern id={`${chartId}-pending-review`} width="8" height="8" patternUnits="userSpaceOnUse" patternTransform="rotate(45)">
                  <rect width="8" height="8" fill="var(--md-tertiary-container, #473119)" />
                  <path d="M0 0V8" stroke="var(--md-tertiary, var(--usage-review-amber))" strokeWidth="3" />
                </pattern>
              </defs>
              <CartesianGrid vertical={false} stroke="var(--md-outline-variant, #303030)" />
              <XAxis dataKey="label" tickMargin={8} tickLine={false} axisLine={false} interval="preserveStartEnd" minTickGap={18} height={28} tick={{ fontSize: 10, fill: "var(--md-on-primary-container, #a3a3a3)" }} />
              <YAxis yAxisId="time" domain={range === "today" ? [0, 60] : undefined} tickLine={false} axisLine={false} width={44} tickFormatter={v => `${v}m`} tick={{ fill: "var(--md-on-primary-container, #a3a3a3)" }} />
              <Tooltip cursor={false} content={({ active, payload }) => {
                const point = payload?.[0]?.payload
                if (!active || !point) return null
                return <div className="usage-session-tooltip"><b>{point.label}</b><span>{point.today ? `${point.human} active heartbeat ${point.human === 1 ? "minute" : "minutes"}` : `All harnesses · ${Math.round(point.credited)}m human time credited`}</span>{point.pendingReview > 0 && <span className="pending-review-label">{Math.round(point.pendingReview)}m imported time awaiting authenticity review</span>}{point.agent > 0 && <span>Agent runtime · {Math.round(point.agent)}m estimated, not credited</span>}</div>
              }} />
              <Bar yAxisId="time" dataKey="human" name={range === "today" ? "Active heartbeat minutes" : "Human time · credited"} stackId="human" maxBarSize={28} radius={[10, 10, 3, 3]} fill="var(--md-primary, #6488b6)" isAnimationActive animationDuration={700} />
              {range !== "today" && <Bar yAxisId="time" dataKey="pendingReview" name="Imported human time · pending review" stackId="human" maxBarSize={28} radius={[10, 10, 3, 3]} fill={`url(#${chartId}-pending-review)`} isAnimationActive animationDuration={700} />}
              {range !== "today" && <Bar yAxisId="time" dataKey="agent" name="Agent runtime · estimate" maxBarSize={28} radius={[10, 10, 3, 3]} fill="var(--md-tertiary, #a8c6e7)" isAnimationActive animationDuration={700} />}
            </BarChart></ChartContainer>
            <div className="usage-chart-legend"><span><i className="usage-legend-human" />{range === "today" ? "Active heartbeat minutes" : "Human time · credited"}</span>{range !== "today" && <><span><i className="usage-legend-pending" />Imported time · awaiting review</span><span><i className="usage-legend-agent" />Agent runtime · estimate</span></>}</div>
          </> : <p className="usage-empty">{range === "today" ? "No hourly activity recorded today." : "No chart data for these dates."}</p>}
        </div>
      </div>
      <div className="usage-totals"><div><span>Credited time</span><b>{duration(usage.credited_seconds)}</b></div><div><span>Session prompt turns</span><b>{usage.prompt_count.toLocaleString()}</b></div><div className="usage-score-total"><span>Hacker Score</span><b>{usage.hacker_score_permille == null ? "—" : `${(usage.hacker_score_permille / 10).toFixed(1)}%`}</b><svg className="usage-score-wave" viewBox="0 0 200 20" preserveAspectRatio="none" aria-hidden="true"><path className="usage-score-wave-line" pathLength="1" d="M2 10 C10 2 18 18 26 10 S42 2 50 10 S66 18 74 10 S90 2 98 10 S114 18 122 10 S138 2 146 10 S162 18 170 10 S186 2 198 10" /></svg></div><div><span>Projects</span><b>{usage.projects.length}</b></div></div>
      {(usage.pending_review_seconds ?? 0) > 0 && <p className="pending-review-summary"><b>{duration(usage.pending_review_seconds ?? 0)}</b> of imported human time is awaiting admin authenticity review. It is not included in credited time.</p>}
      <p className="usage-hourly-note">{range === "today" ? "The chart shows active minutes from tracking signals. See credited time above." : range === "all" ? "The chart shows the last 30 days. Totals cover all recorded time." : "The chart uses your local dates and groups longer ranges by week."}</p>
      <details className="usage-score-explainer"><summary>What Hacker Score measures</summary><p>Hacker Score is a session average weighted by prompt turns in this range. Each session combines four derived factors:</p><ul><li><b>Presence:</b> human activity observed during the session.</li><li><b>Evidence:</b> recorded human edits or commits supporting the work.</li><li><b>Specification:</b> how much useful direction and information prompts add.</li><li><b>Diligence:</b> observed iteration and follow-through patterns.</li></ul><p>Those factors multiply on a 0–100% scale. Outcome verification is a separate gate for submitted credit. Hacker Score is not a fraud probability and does not add time.</p></details>
    </section>

    <div className="usage-sections">
      <section className="usage-section" aria-labelledby="harness-title"><header><div><h3 id="harness-title">Your harnesses</h3><p>Credited time by harness</p></div></header>
        {usage.harnesses.length ? usage.harnesses.map(harness => { const isManual = harness.harness.toLowerCase() === "your coding agent"; const label = isManual ? "Manual / other agent" : harness.harness; const percent = usage.credited_seconds ? Math.min(100, harness.credited_seconds / usage.credited_seconds * 100) : 0; return <div className="usage-harness" key={harness.harness} style={{ "--harness-color": colorFor(harness.harness) } as React.CSSProperties}><TechnologyMark kind="harness" value={isManual ? "Other" : harness.harness} className="size-7"/><div className="usage-harness-label"><b>{label}</b><div className="usage-track" role="meter" aria-label={`${label} share of credited time`} aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(percent)}><span style={{ width: `${percent}%` }}/></div></div><div className="usage-harness-value"><b>{duration(harness.credited_seconds)}</b><small>{Math.round(percent)}% of credit · {harness.session_count} {harness.session_count === 1 ? "session" : "sessions"}</small></div></div> }) : <p className="usage-empty">No harness activity for these dates.</p>}
      </section>

      <section className="usage-section" aria-labelledby="projects-title"><header><div><h3 id="projects-title">Your projects</h3>{usage.main_language && <p>Main language · {usage.main_language}{usage.auxiliary_languages.length ? ` · also ${usage.auxiliary_languages.join(", ")}` : ""}</p>}</div></header>
        {usage.projects.length ? usage.projects.map(project => { const projectLanguage = project.main_language ?? project.auxiliary_languages[0]; return <a className="usage-project" href={project.id ? `/projects/${project.id}` : "/projects"} key={`${project.id ?? "project"}-${project.name}`}><span className="usage-project-mark" aria-hidden="true">{projectLanguage ? <TechnologyMark kind="language" value={projectLanguage} className="size-7"/> : <FolderCode className="size-5"/>}</span><div className="usage-project-name"><b>{project.name}</b><div className="usage-project-languages">{[project.main_language, ...project.auxiliary_languages].filter((language): language is string => Boolean(language)).map(language => <span key={language}><TechnologyMark kind="language" value={language} className="size-4"/>{language}</span>)}{!project.main_language && project.auxiliary_languages.length === 0 && <span>Language unavailable</span>}</div></div><div className="usage-project-value"><b>{duration(project.credited_seconds)}</b>{project.session_count != null && <small>{project.session_count} {project.session_count === 1 ? "session" : "sessions"}</small>}<small>{project.hacker_score_permille == null ? "No score yet" : `${(project.hacker_score_permille / 10).toFixed(1)}% score`}</small></div></a> }) : <p className="usage-empty">No project activity for these dates.</p>}
      </section>

      {latest && previous && <section className="usage-comparison" aria-labelledby="comparison-title"><header><div><h3 id="comparison-title">Compared with your previous session</h3><p>{latest.title} · {latest.harness} compared with {previous.title} · {previous.harness}</p></div></header><div className="usage-comparison-columns"><div><h4>What improved</h4>{better.length ? <ul>{better.map(item => <li key={item}>{item}</li>)}</ul> : <p>No improvement detected.</p>}</div><div><h4>What got worse</h4>{worse.length ? <ul>{worse.map(item => <li key={item}>{item}</li>)}</ul> : <p>No decline detected.</p>}</div></div></section>}
    </div>
  </div>
}
