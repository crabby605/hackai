import { getJson } from "@/app/lib/api"
import { EvidenceBundleList, type EvidenceBundleSummary } from "@/components/evidence-bundle-list"

export default async function EvidencePage() {
  let bundles = await getJson<EvidenceBundleSummary[]>("/api/v1/evidence-bundles")
  if (!bundles) {
    return <section className="state-card"><p className="eyebrow">Evidence</p><h1>Evidence summaries are unavailable.</h1><p>Please try again in a moment.</p></section>
  }

  return <section className="data-page">
    <div className="page-heading"><div><h1>Shared evidence</h1></div></div>
    {bundles.length === 0 ? <p className="empty">No opt-in evidence bundles have been shared.</p> : <EvidenceBundleList bundles={bundles} />}
  </section>
}
