import { notFound, redirect } from "next/navigation"
import { getJson } from "@/app/lib/api"
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card"
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@/components/ui/table"
import { LocalizedDateTime } from "@/components/localized-date-time"

type Me = { is_admin: boolean; is_ultra_admin?: boolean; is_program_reviewer?: boolean }
type Review = { user: { username: string }; program: { name: string }; totals: { session_count: number; credited_seconds: number; human_seconds: number; agent_seconds: number }; sessions: { id: number; session_id?: number; project_id: number; project_name: string; harness: string | null; started_at_ms: number; ended_at_ms: number; credited_seconds: number; human_seconds: number; agent_seconds: number }[]; next_after_id: number | null }
const duration = (seconds: number) => `${Math.floor(seconds / 3600)}h ${Math.floor((seconds % 3600) / 60)}m`

export default async function ProjectReviewPage({ params, searchParams }: { params: Promise<{ slug: string; user_id: string }>; searchParams: Promise<{ project_id?: string; after_id?: string }> }) {
  const { slug, user_id } = await params
  const { project_id, after_id } = await searchParams
  const me = await getJson<Me>("/api/v1/me")
  if (!me) redirect("/login")
  if (!me.is_admin && !me.is_ultra_admin && !me.is_program_reviewer) notFound()
  const query = new URLSearchParams({ limit: "500" })
  if (project_id && /^\d+$/.test(project_id)) query.set("project_id", project_id)
  if (after_id && /^\d+$/.test(after_id)) query.set("after_id", after_id)
  const review = await getJson<Review>(`/api/v1/ysws/programs/${encodeURIComponent(slug)}/users/${encodeURIComponent(user_id)}/review?${query}`)
  if (!review) notFound()
  // ponytail: a session whose blocks straddle a 500-block page shows as one row on each page.
  const rows = new Map<number, Review["sessions"][number]>()
  for (const block of review.sessions) {
    const key = block.session_id ?? block.id
    const row = rows.get(key)
    rows.set(key, row ? { ...row, human_seconds: row.human_seconds + block.human_seconds, agent_seconds: row.agent_seconds + block.agent_seconds, credited_seconds: row.credited_seconds + block.credited_seconds } : block)
  }
  const sessions = [...rows.values()].sort((a, b) => b.started_at_ms - a.started_at_ms)
  const projectName = query.has("project_id") ? review.sessions[0]?.project_name : null
  if (review.next_after_id) query.set("after_id", String(review.next_after_id))
  query.delete("limit")
  const totals = [["Credited time", review.totals.credited_seconds], ["Human activity", review.totals.human_seconds], ["Agent runtime", review.totals.agent_seconds]] as const
  return <section className="dashboard"><div className="dashboard-heading"><div><a className="text-sm underline underline-offset-4" href={`/program-review/${encodeURIComponent(slug)}`}>{review.program.name}</a><h1>{projectName ? `${projectName} by @${review.user.username}` : `@${review.user.username}`}</h1><p>Derived session summaries only. Raw prompts, code, file paths, and tool output remain private.</p></div>{query.has("project_id") && <a className="text-sm font-medium underline underline-offset-4" href={`/disputes?project_id=${query.get("project_id")}&new=1`}>Open discussion</a>}</div>
    <div className="mt-6 grid gap-3 md:grid-cols-3">{totals.map(([label, seconds]) => <Card key={label}><CardHeader><CardTitle className="text-sm">{label}</CardTitle></CardHeader><CardContent className="text-2xl font-medium">{duration(seconds)}</CardContent></Card>)}</div>
    <Card className="mt-6"><CardHeader><CardTitle>{review.totals.session_count} sessions</CardTitle></CardHeader><CardContent><Table><TableHeader><TableRow><TableHead>Started</TableHead><TableHead>Project</TableHead><TableHead>Harness</TableHead><TableHead>Human</TableHead><TableHead>Agent</TableHead><TableHead>Credited</TableHead></TableRow></TableHeader><TableBody>{sessions.map(session => <TableRow key={session.id}><TableCell><LocalizedDateTime value={new Date(session.started_at_ms).toISOString()} /></TableCell><TableCell>{session.project_name}</TableCell><TableCell>{session.harness ?? "Unknown"}</TableCell><TableCell>{duration(session.human_seconds)}</TableCell><TableCell>{duration(session.agent_seconds)}</TableCell><TableCell>{duration(session.credited_seconds)}</TableCell></TableRow>)}</TableBody></Table>{review.next_after_id && <a className="inline-block pt-4 text-sm font-medium underline underline-offset-4" href={`?${query}`}>Later sessions →</a>}</CardContent></Card>
  </section>
}
