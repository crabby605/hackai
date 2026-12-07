"use client"

import { useEffect, useMemo, useState } from "react"
import { getDemoUsage } from "@/app/lib/demo-sessions"
import type { DashboardUsage } from "@/app/lib/dashboard-usage"
import { TechnologyMark } from "@/components/technology-mark"
import { ChartContainer, type ChartConfig } from "@/components/ui/chart"
import { Bar, CartesianGrid, Cell, ComposedChart, Tooltip, XAxis, YAxis } from "recharts"

type Range = "7d" | "30d" | "today" | "all" | "custom"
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
  return { from: end - days * 86_400_000, to: end }
}

export function DashboardUsageOverview({ initial, demo = false, syncLabel }: { initial: DashboardUsage; demo?: boolean; syncLabel: string }) {
  const [range, setRange] = useState<Range>("7d")
  const [customDays, setCustomDays] = useState(21)
  const [usage, setUsage] = useState(initial)
  const [loading, setLoading] = useState(false)
  const rangeBounds = useMemo(() => bounds(range, customDays), [range, customDays])
  const primaryHarnessColor = colorFor(usage.harnesses?.[0]?.harness ?? "")
  useEffect(() => {
    if (demo) return
    const refreshUsage = () => {
      const selected = bounds(range, customDays)
      const params = new URLSearchParams()
      params.set("timezone_offset_minutes", String(new Date().getTimezoneOffset()))
      if (selected.from != null && selected.to != null) {
        params.set("from_ms", String(selected.from))
        params.set("to_ms", String(selected.to))
      }
      void fetch(`/api/v1/dashboard/usage?${params}`, { credentials: "include", cache: "no-store" })
        .then(response => response.ok ? response.json() as Promise<DashboardUsage> : null)
        .then(next => { if (next) setUsage(next) })
        .catch(() => {})
    }
    // The server cannot know the browser's timezone during SSR. Refresh once
    // after hydration so the first chart uses the viewer's local calendar day.
    refreshUsage()
    if (typeof EventSource === "undefined") return
    const stream = new EventSource("/api/v1/sse")
    stream.addEventListener("sync", refreshUsage)
    stream.addEventListener("lag", refreshUsage)
    return () => stream.close()
  }, [customDays, demo, range])
  const updateRange = async (next: Range, days = customDays) => {
    setRange(next)
    if (next === "custom") setCustomDays(days)
    const selected = bounds(next, days)
    if (demo) {
      setUsage(getDemoUsage(selected.from, selected.to))
      return
    }
    const params = new URLSearchParams()
    params.set("timezone_offset_minutes", String(new Date().getTimezoneOffset()))
    if (selected.from != null && selected.to != null) {
      params.set("from_ms", String(selected.from))
      params.set("to_ms", String(selected.to))
    }
    setLoading(true)
    try {
      const response = await fetch(`/api/v1/dashboard/usage${params.size ? `?${params}` : ""}`, { credentials: "include", cache: "no-store" })
      if (response.ok) setUsage(await response.json() as DashboardUsage)
    } finally { setLoading(false) }
  }
  const latest = usage.comparison.latest
  const previous = usage.comparison.previous
  const primaryHarness = usage.harnesses[0]?.harness ?? "Other"
  const chartData = (() => {
    if (range === "today") {
      return (usage.hours ?? Array.from({ length: 24 }, (_, hour) => ({ hour: `${String(hour).padStart(2, "0")}:00`, active_minutes: 0 }))).map((hour, index) => ({
        id: hour.hour,
        label: hour.hour,
        human: hour.active_minutes,
        agent: 0,
        credited: hour.active_minutes,
        pendingReview: 0,
        harness: primaryHarness,
        harnessColor: primaryHarnessColor,
        today: true,
        index,
      }))
    }
    const sessions = usage.sessions ?? []
    const byDay = new Map((sessions.length ? [] : usage.days ?? []).map(day => [day.day, day]))
    for (const session of sessions) {
      const date = new Date(session.started_at)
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
    const firstDay = rangeBounds.from == null
      ? (usage.days ?? []).at(0)?.day ?? sessions.map(session => localDay(new Date(session.started_at))).sort()[0]
      : localDay(new Date(rangeBounds.from))
    const lastDay = rangeBounds.to == null
      ? (usage.days ?? []).at(-1)?.day ?? sessions.map(session => localDay(new Date(session.started_at))).sort().at(-1)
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
        harness: primaryHarness,
        harnessColor: primaryHarnessColor,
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
  const peakActivity = chartData.reduce<(typeof chartData)[number] | null>((peak, point) => point.human > 0 && (!peak || point.human > peak.human) ? point : peak, null)
  const dateLabel = (value: number) => {
    const date = new Date(value)
    const options: Intl.DateTimeFormatOptions = { month: "short", day: "numeric" }
    if (date.getFullYear() !== new Date().getFullYear()) options.year = "numeric"
    return new Intl.DateTimeFormat(undefined, options).format(date)
  }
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
    if (latest.attempts > previous.attempts) better.push(`${latest.attempts - previous.attempts} more prompt turns were captured.`)
    if (latest.attempts < previous.attempts) worse.push(`${previous.attempts - latest.attempts} fewer prompt turns were captured.`)
  }
  const tabs: [Range, string][] = [["7d", "7 days"], ["30d", "30 days"], ["today", "Today"], ["all", "All time"]]

  return <div className="dashboard-usage" aria-busy={loading}>
    <section className="usage-hero" aria-labelledby="usage-title">
      <header className="usage-heading">
        <div><div className="usage-heading-kicker"><p className="usage-eyebrow">WORKSPACE / OVERVIEW</p><div className="usage-heading-status">{demo && <span>Demo data</span>}<span>{loading ? "Updating" : syncLabel}</span></div></div><h2 id="usage-title">Activity</h2><p>{rangeBounds.from == null ? "All recorded time" : `${dateLabel(rangeBounds.from)} – ${dateLabel((rangeBounds.to ?? Date.now()) - 1)}`} · {usage.session_count} sessions</p>
          {(usage.main_language || usage.auxiliary_languages.length > 0) && <div className="usage-language-identity" aria-label="Languages used in this range">
            {usage.main_language && <span><TechnologyMark kind="language" value={usage.main_language} className="size-4"/>{usage.main_language}</span>}
            {usage.auxiliary_languages.map(language => <span key={language}><TechnologyMark kind="language" value={language} className="size-4"/>{language}</span>)}
          </div>}
        </div>
        <div className="usage-ranges" role="group" aria-label="Activity date range">
          {tabs.map(([value, label]) => <button key={value} type="button" aria-pressed={range === value} onClick={() => void updateRange(value)}>{label}</button>)}
          <button type="button" aria-pressed={range === "custom"} onClick={() => void updateRange("custom")}>Custom</button>
        </div>
      </header>
      {range === "custom" && <label className="usage-slider">Range · {customDays} days<input type="range" min="1" max="366" value={customDays} onChange={event => setCustomDays(Number(event.target.value))} onPointerUp={() => void updateRange("custom", customDays)} onKeyUp={() => void updateRange("custom", customDays)} /></label>}
      <div className="usage-summary">
        <div className="usage-chart-copy"><span>{range === "today" ? "Human activity today" : "Human time credited"}</span><strong>{duration(usage.credited_seconds)}</strong><p>{duration(usage.human_seconds)} human activity · {duration(usage.agent_seconds)} agent runtime estimate (not credited)</p></div>
        <div className="usage-chart" style={{ "--primary-harness": primaryHarnessColor } as React.CSSProperties} aria-label="Human activity over time; solid bars show human time and striped bars show uncredited estimated agent runtime">
          {chartData.length ? <>
            <div className="usage-chart-heading"><span>{range === "today" ? "Activity by hour" : "Activity history"}</span>{peakActivity && <span>{range === "today" ? `Peak · ${peakActivity.label}` : `Peak · ${peakActivity.label}`}</span>}</div>
            <ChartContainer config={usageTrendConfig} className="h-full w-full min-h-0" initialDimension={{ width: 640, height: 180 }}><ComposedChart data={chartData} margin={{ top: 10, right: 12, bottom: 0, left: 4 }}>
            <defs>{chartData.map(point => <pattern key={point.id} id={`agent-stripe-${point.id}`} width="8" height="8" patternUnits="userSpaceOnUse" patternTransform="rotate(45)"><rect width="8" height="8" fill="#171717" /><path d="M0 0V8" stroke={point.harnessColor} strokeOpacity="0.72" strokeWidth="3" /></pattern>)}</defs>
              <CartesianGrid vertical={false} stroke="#303030" />
              <XAxis dataKey="label" tickLine={false} axisLine={false} interval="preserveStartEnd" minTickGap={18} height={28} tick={{ fontSize: 10 }} />
              <YAxis yAxisId="time" tickLine={false} axisLine={false} width={44} tickFormatter={v => `${v}m`} />
              <Tooltip content={({ active, payload }) => {
        const point = payload?.[0]?.payload
                if (!active || !point) return null
                return <div className="usage-session-tooltip"><b>{point.label}</b><span>{point.today ? "Human activity" : `${point.harness} · ${Math.round(point.credited)}m human time credited`}</span>{point.pendingReview > 0 && <span className="pending-review-label">{Math.round(point.pendingReview)}m imported time awaiting authenticity review</span>}{point.agent > 0 && <span>Agent runtime · {Math.round(point.agent)}m estimated, not credited</span>}</div>
              }} />
              <Bar yAxisId="time" dataKey="human" name={range === "today" ? "Human activity" : "Human time · credited"} stackId="time" maxBarSize={range === "today" ? 16 : 28} radius={[4, 4, 0, 0]} fillOpacity={0.82}>{chartData.map(point => <Cell key={point.id} fill={point.harnessColor} fillOpacity={0.82} />)}</Bar>
              {range !== "today" && <Bar yAxisId="time" dataKey="pendingReview" name="Imported human time · pending review" stackId="time" maxBarSize={28} radius={[4, 4, 0, 0]} fill="#f59e0b" fillOpacity={0.92} />}
              {range !== "today" && <Bar yAxisId="time" dataKey="agent" name="Agent runtime · estimate" stackId="time" maxBarSize={28} radius={[4, 4, 0, 0]}>{chartData.map(point => <Cell key={point.id} fill={`url(#agent-stripe-${point.id})`} />)}</Bar>}
            </ComposedChart></ChartContainer>
            <div className="usage-chart-legend"><span><i className="usage-legend-human" />{range === "today" ? "Human activity" : "Human time · credited"}</span>{range !== "today" && <><span><i className="usage-legend-pending" />Imported time · awaiting review</span><span><i className="usage-legend-agent" />Agent runtime · estimate</span></>}</div>
          </> : <p className="usage-empty">No recorded activity in this range.</p>}
        </div>
      </div>
      <div className="usage-totals"><div><span>Credited time</span><b>{duration(usage.credited_seconds)}</b></div><div><span>Prompts</span><b>{usage.prompt_count.toLocaleString()}</b></div><div><span>Hacker Score</span><b>{usage.hacker_score_permille == null ? "—" : `${(usage.hacker_score_permille / 10).toFixed(1)}%`}</b></div><div><span>Projects</span><b>{usage.projects.length}</b></div></div>
      {(usage.pending_review_seconds ?? 0) > 0 && <p className="pending-review-summary"><b>{duration(usage.pending_review_seconds ?? 0)}</b> of imported human time is awaiting admin authenticity review. It is not included in credited time.</p>}
      <p className="usage-hourly-note">{range === "today" ? "Activity is grouped by hour." : "Activity is grouped by day; longer ranges are grouped by week."} Only human time is credited. Hacker Score is reported separately.</p>
      <details className="usage-score-explainer"><summary>What Hacker Score measures</summary><p>Hacker Score is the average session score in this range. Each session combines four derived factors:</p><ul><li><b>Presence:</b> human activity observed during the session.</li><li><b>Evidence:</b> recorded human edits or commits supporting the work.</li><li><b>Specification:</b> how much useful direction and information prompts add.</li><li><b>Diligence:</b> observed iteration and follow-through patterns.</li></ul><p>Those factors multiply on a 0–100% scale. Outcome verification is a separate gate for submitted credit. Hacker Score is not a fraud probability and does not add time.</p></details>
    </section>

    <div className="usage-sections">
      <section className="usage-section" aria-labelledby="harness-title"><header><div><h3 id="harness-title">Your harnesses</h3><p>Credited time by harness</p></div><span>Selected range</span></header>
        {usage.harnesses.length ? usage.harnesses.map(harness => <div className="usage-harness" key={harness.harness} style={{ "--harness-color": colorFor(harness.harness) } as React.CSSProperties}><TechnologyMark kind="harness" value={harness.harness} className="size-7"/><div className="usage-harness-label"><b>{harness.harness}</b><div className="usage-track"><i style={{ width: `${usage.credited_seconds ? Math.max(2, harness.credited_seconds / usage.credited_seconds * 100) : 0}%` }} /></div></div><div className="usage-harness-value"><b>{duration(harness.credited_seconds)}</b><small>{usage.session_count ? Math.round(harness.session_count / usage.session_count * 100) : 0}% · {harness.session_count} sessions</small></div></div>) : <p className="usage-empty">Harness totals appear after a session syncs.</p>}
      </section>

      <section className="usage-section" aria-labelledby="projects-title"><header><div><h3 id="projects-title">Your projects</h3><p>Main language{usage.main_language ? ` · ${usage.main_language}` : ""}{usage.auxiliary_languages.length ? ` · also ${usage.auxiliary_languages.join(", ")}` : ""}</p></div><span>Recent activity</span></header>
        {usage.projects.length ? usage.projects.map(project => <a className="usage-project" href={project.id ? `/projects/${project.id}` : "/projects"} key={`${project.id ?? "project"}-${project.name}`}><TechnologyMark kind="language" value={project.main_language ?? "Other"} className="size-8"/><div className="usage-project-name"><b>{project.name}</b><div className="usage-project-languages">{[project.main_language, ...project.auxiliary_languages].filter((language): language is string => Boolean(language)).map(language => <span key={language}><TechnologyMark kind="language" value={language} className="size-4"/>{language}</span>)}{!project.main_language && project.auxiliary_languages.length === 0 && <span>Language not detected</span>}</div></div><div className="usage-project-value"><b>{duration(project.credited_seconds)}</b><small>{project.hacker_score_permille == null ? "No score yet" : `${(project.hacker_score_permille / 10).toFixed(1)}% score`}</small></div></a>) : <p className="usage-empty">Your tracked projects appear here after syncing activity.</p>}
      </section>
    </div>

    {latest && previous && <section className="usage-comparison" aria-labelledby="comparison-title"><header><div><h3 id="comparison-title">Compared with your previous session</h3><p>{latest.title} · {latest.harness} compared with {previous.title} · {previous.harness}</p></div></header><div className="usage-comparison-columns"><div><h4>What went better</h4>{better.length ? <ul>{better.map(item => <li key={item}>{item}</li>)}</ul> : <p>No clear improvement signal in the captured data.</p>}</div><div><h4>What changed negatively</h4>{worse.length ? <ul>{worse.map(item => <li key={item}>{item}</li>)}</ul> : <p>No negative change signal in the captured data.</p>}</div></div></section>}
  </div>
}
