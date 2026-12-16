import { notFound, redirect } from "next/navigation"
import { getJson } from "@/app/lib/api"
import { Badge } from "@/components/ui/badge"
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card"
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@/components/ui/table"

type Me = { is_admin: boolean; is_ultra_admin?: boolean; is_program_reviewer?: boolean }
type Project = { id: number; name: string; owner_id: number; username: string; episodes: number; human_seconds: number; agent_seconds: number; credited_seconds: number }
type Response = { program: { name: string; slug: string }; projects: Project[] }
const duration = (seconds: number) => `${Math.floor(seconds / 3600)}h ${Math.floor((seconds % 3600) / 60)}m`

export default async function ProgramProjectsPage({ params }: { params: Promise<{ slug: string }> }) {
  const { slug } = await params
  const me = await getJson<Me>("/api/v1/me")
  if (!me) redirect("/login")
  if (!me.is_admin && !me.is_ultra_admin && !me.is_program_reviewer) notFound()
  const data = await getJson<Response>(`/api/v1/ysws/programs/${encodeURIComponent(slug)}/projects`)
  if (!data) notFound()
  return <section className="dashboard"><div className="dashboard-heading"><div><h1>{data.program.name}</h1><p>{data.projects.length} shared project{data.projects.length === 1 ? "" : "s"}</p></div></div>
    <Card className="mt-6"><CardContent className="pt-2"><Table><TableHeader><TableRow><TableHead>Project</TableHead><TableHead>Builder</TableHead><TableHead>Sessions</TableHead><TableHead>Human time</TableHead><TableHead>Agent time</TableHead><TableHead>Credited</TableHead><TableHead /></TableRow></TableHeader><TableBody>{data.projects.map(project => <TableRow key={project.id}><TableCell><a className="font-medium underline underline-offset-4" href={`/program-review/${encodeURIComponent(slug)}/user/${project.owner_id}?project_id=${project.id}`}>{project.name}</a></TableCell><TableCell>@{project.username}</TableCell><TableCell>{project.episodes}</TableCell><TableCell>{duration(project.human_seconds)}</TableCell><TableCell>{duration(project.agent_seconds)}</TableCell><TableCell><Badge variant="secondary">{duration(project.credited_seconds)}</Badge></TableCell><TableCell><a className="text-sm font-medium underline underline-offset-4" href={`/disputes?project_id=${project.id}&new=1`}>Open discussion</a></TableCell></TableRow>)}</TableBody></Table>{!data.projects.length && <p className="py-6 text-sm text-muted-foreground">No projects in this program have been shared for review yet.</p>}</CardContent></Card>
  </section>
}
