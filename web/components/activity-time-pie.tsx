"use client"

import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card"
import { ChartContainer, ChartTooltip, ChartTooltipContent, type ChartConfig } from "@/components/ui/chart"
import { Pie, PieChart } from "recharts"

export type ActivitySeconds = Partial<Record<"writing" | "reading" | "waiting", number>>

const config = {
  writing: { label: "Writing", color: "var(--md-primary)" },
  reading: { label: "Reading", color: "var(--md-tertiary)" },
  waiting: { label: "Waiting", color: "#f59e0b" },
} satisfies ChartConfig

const categories = ["writing", "reading", "waiting"] as const

function formatTime(seconds: number) {
  const minutes = Math.floor(seconds / 60)
  const hours = Math.floor(minutes / 60)
  return hours > 0 ? `${hours}h ${minutes % 60}m` : `${minutes}m ${seconds % 60}s`
}

export function ActivityTimePie({ totals, title = "Activity timers", description, agentSeconds, emptyMessage = "No timed activity to chart yet." }: {
  totals?: ActivitySeconds | null
  title?: string
  description?: string
  agentSeconds?: number
  emptyMessage?: string
}) {
  const slices = categories.map(kind => ({
    kind,
    seconds: totals?.[kind],
    fill: `var(--color-${kind})`,
  }))
  const chartData = slices.filter(slice => (slice.seconds ?? 0) > 0)
  return <Card>
    <CardHeader>
      <CardTitle>{title}</CardTitle>
      {description && <CardDescription>{description}</CardDescription>}
    </CardHeader>
    <CardContent className="flex flex-wrap items-center gap-4">
      {agentSeconds != null && <dl className="w-full text-sm"><div className="flex justify-between gap-4"><dt>Agent runtime (estimated)</dt><dd className="tabular-nums">{formatTime(agentSeconds)}</dd></div></dl>}
      {chartData.length > 0 ? (
        <ChartContainer config={config} className="aspect-square h-32 w-32 shrink-0">
          <PieChart accessibilityLayer>
            <ChartTooltip content={<ChartTooltipContent hideLabel nameKey="kind" />} />
            <Pie data={chartData} dataKey="seconds" nameKey="kind" innerRadius="55%" />
          </PieChart>
        </ChartContainer>
      ) : <p className="text-sm text-muted-foreground">{emptyMessage}</p>}
      <dl className="grid min-w-32 gap-2 text-sm">
        {slices.map(({ kind, seconds }) => <div key={kind} className="flex items-center justify-between gap-4">
          <dt className="flex items-center gap-2"><span aria-hidden="true" className="size-2 rounded-full" style={{ backgroundColor: config[kind].color }} />{config[kind].label}</dt>
          <dd className="tabular-nums">{seconds == null ? "—" : formatTime(seconds)}</dd>
        </div>)}
      </dl>
    </CardContent>
  </Card>
}
