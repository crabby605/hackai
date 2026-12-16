import { notFound, redirect } from "next/navigation"
import { getJson } from "@/app/lib/api"
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card"

type Me = { is_admin: boolean; is_ultra_admin?: boolean; is_program_reviewer?: boolean }
type Program = { id: number; slug: string; name: string }

export default async function ProgramReviewHome() {
  const me = await getJson<Me>("/api/v1/me")
  if (!me) redirect("/login")
  if (!me.is_admin && !me.is_ultra_admin && !me.is_program_reviewer) notFound()
  const isAdmin = me.is_admin || me.is_ultra_admin
  const programs = await getJson<Program[]>("/api/v1/ysws/programs") ?? []
  return <section className="dashboard"><div className="dashboard-heading"><div><h1>Program reviews</h1><p>{isAdmin ? "All YSWS programs. Projects appear once their owners share them for review." : "Programs you review. Projects appear once their owners share them for review."}</p></div></div>
    <div className="mt-6 grid gap-3 md:grid-cols-2">{programs.map(program => <a key={program.id} href={`/program-review/${encodeURIComponent(program.slug)}`}><Card className="h-full transition-colors hover:bg-muted/40"><CardHeader><CardTitle>{program.name}</CardTitle></CardHeader><CardContent><span className="text-sm text-muted-foreground">Open shared projects →</span></CardContent></Card></a>)}</div>
    {!programs.length && <Card className="mt-6"><CardContent className="pt-6 text-sm text-muted-foreground">{isAdmin ? "No YSWS programs are available yet." : "No programs are assigned to your reviewer account yet."}</CardContent></Card>}
  </section>
}
