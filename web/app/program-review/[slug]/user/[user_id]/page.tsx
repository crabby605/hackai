import { notFound, redirect } from "next/navigation"
import { getJson } from "@/app/lib/api"
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card"
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@/components/ui/table"
import { LocalizedDateTime } from "@/components/localized-date-time"

type Me = { is_admin: boolean; is_ultra_admin?: boolean; is_program_reviewer?: boolean }
type Review = { user: { username: string }; program: { name: string }; totals: { session_count: number; credited_seconds: number; human_seconds: number; agent_seconds: number }; sessions: { id: number; project_id: number; project_name: string; harness: string | null; started_at_ms: number; ended_at_ms: number; credited_seconds: number; human_seconds: number; agent_seconds: number }[]; next_after_id: number | null }
const duration = (seconds: number) => `${Math.floor(seconds / 3600)}h ${Math.floor((seconds % 3600) / 60)}m`

export default async function ProjectReviewPage({ params }: { params: Promise<{ slug: string; user_id: string }> }) {
  const { slug, user_id } = await params
  const me = await getJson<Me>("/api/v1/me")
  if (!me) redirect("/login")
  if (!me.is_admin && !me.is_ultra_admin && !me.is_program_reviewer) notFound()
  const review = await getJson<Review>(`/api/v1/ysws/programs/${encodeURIComponent(slug)}/users/${encodeURIComponent(user_id)}/review?limit=100`)
  if (!review) notFound()
  const totals = [["Credited time", review.totals.credited_seconds], ["Human activity", review.totals.human_seconds], ["Agent runtime", review.totals.agent_seconds]] as const
  return <section className="dashboard"><p className="eyebrow"><a href={`/program-review/${encodeURIComponent(slug)}`}>{review.program.name}</a> / @{review.user.username}</p><div className="dashboard-heading"><div><h1>Review activity</h1><p>Derived session summaries only. Raw prompts, code, file paths, and tool output remain private.</p></div></div>
    <div className="mt-6 grid gap-3 md:grid-cols-3">{totals.map(([label, seconds]) => <Card key={label}><CardHeader><CardTitle className="text-sm">{label}</CardTitle></CardHeader><CardContent className="text-2xl font-medium">{duration(seconds)}</CardContent></Card>)}</div>
    <Card className="mt-6"><CardHeader><CardTitle>{review.totals.session_count} sessions</CardTitle></CardHeader><CardContent><Table><TableHeader><TableRow><TableHead>Started</TableHead><TableHead>Project</TableHead><TableHead>Harness</TableHead><TableHead>Human</TableHead><TableHead>Agent</TableHead><TableHead>Credited</TableHead></TableRow></TableHeader><TableBody>{review.sessions.map(session => <TableRow key={session.id}><TableCell><LocalizedDateTime value={new Date(session.started_at_ms).toISOString()} /></TableCell><TableCell>{session.project_name}</TableCell><TableCell>{session.harness ?? "Unknown"}</TableCell><TableCell>{duration(session.human_seconds)}</TableCell><TableCell>{duration(session.agent_seconds)}</TableCell><TableCell>{duration(session.credited_seconds)}</TableCell></TableRow>)}</TableBody></Table>{review.next_after_id && <p className="pt-4 text-sm text-muted-foreground">More sessions are available through the paginated review API.</p>}</CardContent></Card>
  </section>
}
