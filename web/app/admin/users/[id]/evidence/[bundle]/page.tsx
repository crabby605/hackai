import { ReviewTimes } from "../../review-time"
import { getJson } from "@/app/lib/api"
import { notFound } from "next/navigation"
import Link from "next/link"
import { EvidenceTimeline } from "./evidence-timeline"

type Bundle = {
  integrity_status: "verified" | "mismatch" | "key_unavailable" | "unsigned"
  processor_version: string
  formula_version: string
  event_count: number
  events: { event_id: string; occurred_at: string; event_kind: string; session_id_hash: string }[]
}

const labels = {
  verified: "Stored events match the signed receipt",
  mismatch: "Receipt verification failed",
  key_unavailable: "Signing key unavailable",
  unsigned: "No signed receipt",
}

export default async function EvidenceReview({ params }: { params: Promise<{ id: string; bundle: string }> }) {
  const { id, bundle } = await params
  const account = encodeURIComponent(id)
  const evidence = await getJson<Bundle>(`/api/v1/admin/users/${account}/evidence-bundles/${encodeURIComponent(bundle)}`)
  if (!evidence) notFound()
  return <section className="data-page mx-auto w-full min-w-0 max-w-6xl space-y-5 px-4">
    <Link className="underline" href={`/admin/users/${account}`}>Back to account</Link>
    <header className="flex min-w-0 flex-wrap items-start justify-between gap-4">
      <div className="min-w-0"><p className="eyebrow">Evidence review</p><h1 className="break-words">Bundle timeline</h1><p className="heading-copy">{evidence.event_count.toLocaleString()} events · {evidence.processor_version} · {evidence.formula_version}</p></div>
      <span className="max-w-full rounded-full border px-3 py-1 text-sm">{labels[evidence.integrity_status] ?? "Verification unavailable"}</span>
    </header>
    <p className="item-meta">Receipt status verifies the stored event records. Session groups and event counts are summaries of client reported activity.</p>
    <ReviewTimes accountId={id}><EvidenceTimeline events={evidence.events} /></ReviewTimes>
  </section>
}
