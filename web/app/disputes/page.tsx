import { getJson, isDemoModeEnabled } from "@/app/lib/api"
import { DisputesChat, type Dispute, type DisputeProject } from "./disputes-chat"

export default async function DisputesPage({ searchParams }: { searchParams: Promise<{ project_id?: string; new?: string }> }) {
  const query = await searchParams
  const [disputes, projects] = await Promise.all([
    getJson<Dispute[]>("/api/v1/disputes"),
    getJson<DisputeProject[]>("/api/v1/disputes/projects"),
  ])
  const me = await getJson<{ is_admin?: boolean; is_ultra_admin?: boolean; is_program_reviewer?: boolean }>("/api/v1/me")
  const demoMode = await isDemoModeEnabled()
  const demoDisputes: Dispute[] = [
    { id: -1, project_id: 1, project_name: "ironbind", program_name: "Summer of Making", owner_username: "demo-builder", subject: "Clarify a 42 minute time discrepancy", status: "waiting_on_builder", updated_at: new Date(Date.now() - 18 * 60_000).toISOString(), latest_message: "The session export and dashboard differ by 42 minutes. Can you clarify which history was imported?", latest_author_username: "demo-admin", is_owner: false },
    { id: -2, project_id: 2, project_name: "hackai", program_name: null, owner_username: "demo-builder", subject: "Confirm project activity dates", status: "resolved", updated_at: new Date(Date.now() - 4 * 60 * 60_000).toISOString(), latest_message: "The project timestamps are now aligned with the local session dates.", latest_author_username: "demo-builder", is_owner: false },
  ]
  const demoProjects: DisputeProject[] = [
    { id: 1, name: "ironbind", program_name: "Summer of Making", owner_username: "demo-builder", is_owner: true },
    { id: 2, name: "hackai", program_name: null, owner_username: "demo-builder", is_owner: true },
  ]
  const demoMessages = [
    { id: -11, author_id: 9, author_username: "demo-admin", body: "The session export totals 2h 14m, while the dashboard credits 1h 32m. The 42 minute difference appears to be imported history. Can you confirm which dates and sessions belong to this project?", created_at: new Date(Date.now() - 42 * 60_000).toISOString(), mine: true },
    { id: -12, author_id: 1, author_username: "demo-builder", body: "Those 42 minutes are a local transcript import from before tracking was enabled. I’ll add the source dates to the project notes so that period is clear for review.", created_at: new Date(Date.now() - 31 * 60_000).toISOString(), mine: false },
    { id: -13, author_id: 9, author_username: "demo-admin", body: "Thanks. Please include the imported date range and the session names; that should reconcile the totals.", created_at: new Date(Date.now() - 18 * 60_000).toISOString(), mine: true },
  ]
  const useDemo = demoMode && (!disputes || !projects)
  return <section className="data-page">
    <div className="page-heading"><div><h1>Disputes</h1><p>Clarify project reviews directly with the assigned reviewer or HackAI admin.</p></div></div>
    <DisputesChat initialDisputes={useDemo ? demoDisputes : disputes ?? []} projects={useDemo ? demoProjects : projects ?? []} initialMessages={useDemo ? demoMessages : []} demoMode={useDemo} isAdmin={Boolean(me?.is_admin || me?.is_ultra_admin)} canStartDiscussion={Boolean(me?.is_admin || me?.is_ultra_admin || me?.is_program_reviewer)} initialProjectId={Number(query.project_id) || undefined} initialNew={query.new === "1"} unavailable={!useDemo && (!disputes || !projects)} />
  </section>
}
