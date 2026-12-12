import { getJson } from "@/app/lib/api"
import { DisputesChat, type Dispute, type DisputeProject } from "./disputes-chat"

export default async function DisputesPage() {
  const [disputes, projects] = await Promise.all([
    getJson<Dispute[]>("/api/v1/disputes"),
    getJson<DisputeProject[]>("/api/v1/disputes/projects"),
  ])
  return <section className="data-page">
    <div className="page-heading"><div><p className="eyebrow">Workspace / Project review</p><h1>Disputes</h1><p>Clarify project reviews directly with the assigned reviewer or HackAI admin.</p></div></div>
    <DisputesChat initialDisputes={disputes ?? []} projects={projects ?? []} unavailable={!disputes || !projects} />
  </section>
}
