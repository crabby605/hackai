"use client"

import { useState } from "react"
import { ChartContainer, ChartLegend, ChartLegendContent, ChartTooltip, ChartTooltipContent, type ChartConfig } from "@/components/ui/chart"
import { Bar, CartesianGrid, ComposedChart, Line, XAxis, YAxis } from "recharts"
import { parseTimestamp } from "@/lib/local-time"

const chartConfig = {
  human: { label: "Human time", color: "var(--md-primary)" },
  agent: { label: "Agent time", color: "var(--md-tertiary)" },
  pesdo: { label: "Hacker Score (%)", color: "#f59e0b" },
} satisfies ChartConfig

export interface ActivityOverviewPoint {
  id: string
  title: string
  harness: string
  human: number
  agent: number
  pesdo: number | null
  startedAt: string
}

export function ActivityOverviewChart({ data }: { data: ActivityOverviewPoint[] }) {
  const [harness, setHarness] = useState("all")
  const [sortBy, setSortBy] = useState<"session" | "date" | "harness">("session")
  const harnesses = [...new Set(data.map(point => point.harness))].sort()
  const latest = data.filter(point => harness === "all" || point.harness === harness).slice(0, 12)
  const visible = [...latest].sort((a, b) => {
    if (sortBy === "session") return a.title.localeCompare(b.title) || a.id.localeCompare(b.id)
    if (sortBy === "harness") return a.harness.localeCompare(b.harness) || a.title.localeCompare(b.title)
    return a.startedAt.localeCompare(b.startedAt) || a.id.localeCompare(b.id)
  })
  return <div className="min-w-0">
    <div className="mb-2 flex flex-wrap items-center gap-3 text-sm">
      <label className="flex items-center gap-2">Harness
        <select className="rounded-md border bg-background px-2 py-1" value={harness} onChange={event => setHarness(event.target.value)}>
          <option value="all">All harnesses</option>
          {harnesses.map(value => <option key={value} value={value}>{value.replaceAll("-", " ")}</option>)}
        </select>
      </label>
      <label className="flex items-center gap-2">Sort sessions
        <select className="rounded-md border bg-background px-2 py-1" value={sortBy} onChange={event => setSortBy(event.target.value as typeof sortBy)}>
          <option value="session">Session name</option>
          <option value="date">Date</option>
          <option value="harness">Harness</option>
        </select>
      </label>
    </div>
    <ChartContainer config={chartConfig} className="h-56 w-full">
    <ComposedChart accessibilityLayer data={visible} margin={{ left: 6, right: 8, top: 12 }}>
      <CartesianGrid vertical={false} />
      <XAxis dataKey="title" tickFormatter={title => title.length > 12 ? `${title.slice(0, 11)}…` : title} tickLine={false} axisLine={false} tickMargin={8} interval="preserveStartEnd" />
      <YAxis yAxisId="time" tickLine={false} axisLine={false} tickMargin={8} width={40} tickFormatter={(value) => `${value}m`} />
      <YAxis yAxisId="score" orientation="right" domain={[0, 100]} ticks={[0, 50, 100]} tickFormatter={(value) => `${value}%`} tickLine={false} axisLine={false} tickMargin={8} width={40} />
      <ChartTooltip cursor={false} content={<ChartTooltipContent labelFormatter={(_, payload) => {
        const point: ActivityOverviewPoint | undefined = payload[0]?.payload
        if (!point) return ""
        const date = parseTimestamp(point.startedAt)
        const localTime = Number.isNaN(date.getTime()) ? "Date unavailable" : date.toLocaleString()
        return `${point.title} · #${point.id} · ${point.harness.replaceAll("-", " ")} · ${localTime}`
      }} />} />
      <Bar yAxisId="time" dataKey="human" stackId="time" barSize={14} fill="var(--color-human)" radius={[3, 3, 0, 0]} />
      <Bar yAxisId="time" dataKey="agent" stackId="time" barSize={14} fill="var(--color-agent)" radius={[3, 3, 0, 0]} />
      <Line yAxisId="score" dataKey="pesdo" type="linear" stroke="var(--color-pesdo)" strokeWidth={2.5} dot={{ r: 4, fill: "var(--color-pesdo)", strokeWidth: 0 }} activeDot={{ r: 6 }} />
      <ChartLegend content={<ChartLegendContent />} />
    </ComposedChart>
    </ChartContainer>
  </div>
}
