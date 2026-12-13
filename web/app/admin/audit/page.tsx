import { notFound } from "next/navigation"
import { getJson } from "@/app/lib/api"
import { SearchableRows } from "@/components/searchable-rows"
import { TableCell } from "@/components/ui/table"
import { LocalizedDateTime } from "@/components/localized-date-time"

type Me = { is_admin: boolean; is_ultra_admin?: boolean }
type Entry = { id: number; action: string; details: Record<string, unknown> | null; ip_address: string | null; user_agent: string | null; created_at: string; actor_username: string | null; target_username: string | null }
type ReviewEntry = { id: number; accessed_at: string; ip_address: string | null; user_agent: string | null; reviewer: string; subject: string; program: string; project: string | null }

export default async function AdminAuditPage({ searchParams }: { searchParams: Promise<{ after_id?: string; review_after?: string }> }) {
  const { after_id, review_after } = await searchParams
  const cursor = after_id && /^\d+$/.test(after_id) ? Number(after_id) : null
  const reviewCursor = review_after && /^\d+$/.test(review_after) ? Number(review_after) : null
  const [me, result, reviews] = await Promise.all([
    getJson<Me>("/api/v1/me"),
    getJson<{ entries: Entry[]; next_after_id: number | null }>(`/api/v1/admin/audit-log?limit=200${cursor ? `&after_id=${cursor}` : ""}`),
    getJson<{ entries: ReviewEntry[]; next_after_id: number | null }>(`/api/v1/admin/ysws/review-access-log?limit=200${reviewCursor ? `&after_id=${reviewCursor}` : ""}`),
  ])
  if (!me?.is_admin && !me?.is_ultra_admin) notFound()
  const entries = result?.entries ?? []
  return <section className="dashboard">
    <div className="dashboard-heading"><div><p className="eyebrow">Admin</p><h1>Audit log</h1><p>Account access, role changes, bans, and other moderation actions. Includes request IP and browser user agent where available.</p></div></div>
    <div className="mt-6"><SearchableRows label="Search audit log" headers={["When", "Actor", "Action", "Target", "Details", "Origin"]} rows={entries.map(entry => ({
      id: String(entry.id),
      search: [entry.created_at, entry.actor_username, entry.action, entry.target_username, JSON.stringify(entry.details), entry.ip_address, entry.user_agent].join(" "),
      content: <><TableCell><LocalizedDateTime value={entry.created_at} /></TableCell><TableCell>{entry.actor_username ?? "Deleted account"}</TableCell><TableCell className="font-medium">{entry.action}</TableCell><TableCell>{entry.target_username ?? "—"}</TableCell><TableCell><code className="text-xs">{entry.details ? JSON.stringify(entry.details) : "—"}</code></TableCell><TableCell><span>{entry.ip_address ?? "—"}</span>{entry.user_agent && <small className="block max-w-xs truncate" title={entry.user_agent}>{entry.user_agent}</small>}</TableCell></>,
    }))} /></div>
    {!entries.length && <p className="mt-4 text-sm text-muted-foreground">No audit events recorded yet.</p>}
    {result?.next_after_id && <a className="mt-4 inline-flex rounded-lg border px-4 py-2 text-sm hover:bg-muted" href={`/admin/audit?after_id=${result.next_after_id}`}>Load older events</a>}
    <section className="mt-10"><div className="section-heading"><div><h2>YSWS review access</h2><p>Every reviewer lookup of a shared project summary, with reviewer, program, project, target account, time, and request origin.</p></div></div>
      <div className="mt-3"><SearchableRows label="Search YSWS review access" headers={["When", "Reviewer", "Program", "Project", "Account reviewed", "Origin"]} rows={(reviews?.entries ?? []).map(entry => ({
        id: String(entry.id), search: [entry.accessed_at, entry.reviewer, entry.program, entry.project, entry.subject, entry.ip_address, entry.user_agent].join(" "),
        content: <><TableCell><LocalizedDateTime value={entry.accessed_at} /></TableCell><TableCell>{entry.reviewer}</TableCell><TableCell>{entry.program}</TableCell><TableCell>{entry.project ?? "Program overview"}</TableCell><TableCell>{entry.subject}</TableCell><TableCell><span>{entry.ip_address ?? "—"}</span>{entry.user_agent && <small className="block max-w-xs truncate" title={entry.user_agent}>{entry.user_agent}</small>}</TableCell></>,
      }))} /></div>
      {!reviews?.entries.length && <p className="mt-4 text-sm text-muted-foreground">No project review access recorded yet.</p>}
      {reviews?.next_after_id && <a className="mt-4 inline-flex rounded-lg border px-4 py-2 text-sm hover:bg-muted" href={`/admin/audit?review_after=${reviews.next_after_id}`}>Load older review access</a>}
    </section>
  </section>
}
