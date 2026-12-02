import { getJson } from "@/app/lib/api"
import { notFound } from "next/navigation"
import Link from "next/link"

type Bundle = {
  integrity_status: "verified" | "mismatch" | "key_unavailable" | "unsigned"
  processor_version: string
  formula_version: string
  event_count: number
  events: { event_id: string; occurred_at: string; event_kind: string }[]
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
  return <section className="data-page space-y-4">
    <Link className="underline" href={`/admin/users/${account}`}>Back to account</Link>
    <h1>Evidence verification</h1>
    <p role="status">{labels[evidence.integrity_status] ?? "Verification unavailable"}</p>
    <p className="item-meta">Receipts verify the event data stored at ingestion. Activity originates from the client.</p>
    <p>{evidence.event_count} events · Processor {evidence.processor_version} · Formula {evidence.formula_version}</p>
    <ol className="divide-y">{evidence.events.map(event => <li className="py-2" key={event.event_id}>
      {event.event_kind} · <time>{event.occurred_at}</time>
    </li>)}</ol>
  </section>
}
