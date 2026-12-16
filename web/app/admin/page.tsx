import { notFound } from "next/navigation"
import { getJson, getJsonResult, isDemoModeEnabled } from "@/app/lib/api"
import AccountsTable, { type Account } from "./accounts-table"
import { PreInitReview, type PreInitEpisode } from "./pre-init-review"
import { SearchableRows } from "@/components/searchable-rows"
import { Badge } from "@/components/ui/badge"
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@/components/ui/table"
import { LocalizedDateTime } from "@/components/localized-date-time"

type Me = { is_admin: boolean; is_ultra_admin?: boolean }
type AdminInsights = {
  users: number; public_profiles: number; projects: number; episodes: number; credited_seconds: number; active_installations: number
  active_users_7d: number; resolution_rate_permille: number; failed_batches: number
  harnesses: { harness: string; sessions: number }[]
  projects_list: { id: string; name: string; harnesses?: string[]; owner_id: string; username: string; display_name: string | null; episodes: number; credited_seconds: number; last_active: number | null }[]
  recently_active: { id: string; username: string; display_name: string | null; last_active: number | null; credited_seconds: number }[]
  risky_cases: { id: string; user_id: string; username: string; display_name: string | null; priority: number; status: string; summary: string; opened_at: number | null }[]
}
type Activity = { id: string; username: string; kind: string; occurred_at: string }

function duration(seconds: number) {
  const minutes = Math.floor(seconds / 60)
  return minutes >= 60 ? `${Math.floor(minutes / 60)}h ${minutes % 60}m` : `${minutes}m`
}

export default async function AdminPage({ searchParams }: { searchParams: Promise<{ view?: string }> }) {
  const demoMode = await isDemoModeEnabled()
  const me = demoMode ? { is_admin: true } : await getJson<Me>("/api/v1/me")
  if (!me?.is_admin && !me?.is_ultra_admin) notFound()
  const { view } = await searchParams
  const active = view === "accounts" || view === "analytics" ? view : "review"
  const demoAccounts: Account[] = [
    { id: "sample-1", username: "demo-builder", display_name: "Demo Builder", country_code: "US", profile_public: true, leaderboard_opt_out: false, is_admin: false, ysws_programs: ["Summer of Making"], projects: 3, episodes: 18, credited_seconds: 21_600 },
    { id: "sample-2", username: "demo-reviewer", display_name: "Demo Reviewer", country_code: "IN", profile_public: false, leaderboard_opt_out: true, is_admin: false, ysws_programs: ["Summer of Making", "High Seas"], projects: 1, episodes: 4, credited_seconds: 5_400 },
    { id: "sample-3", username: "sample-admin", display_name: "Sample Admin", country_code: "GB", profile_public: true, leaderboard_opt_out: false, is_admin: true, ysws_programs: [], projects: 2, episodes: 12, credited_seconds: 14_400 },
  ]
  const demoInsights: AdminInsights = {
    users: 5, public_profiles: 3, projects: 8, episodes: 64, credited_seconds: 871_200, active_installations: 7,
    active_users_7d: 4, resolution_rate_permille: 718, failed_batches: 1,
    harnesses: [{ harness: "Claude Code", sessions: 26 }, { harness: "Codex", sessions: 21 }, { harness: "Gemini CLI", sessions: 9 }],
    projects_list: [
      { id: "sample-p1", name: "ironbind", harnesses: ["Codex", "Claude Code"], owner_id: "sample-1", username: "demo-builder", display_name: "Demo Builder", episodes: 18, credited_seconds: 21_600, last_active: Date.now() - 1_200_000 },
      { id: "sample-p2", name: "hackai", harnesses: ["Codex"], owner_id: "sample-3", username: "sample-admin", display_name: "Sample Admin", episodes: 12, credited_seconds: 14_400, last_active: Date.now() - 7_200_000 },
    ],
    recently_active: [
      { id: "sample-1", username: "demo-builder", display_name: "Demo Builder", last_active: Date.now() - 1_200_000, credited_seconds: 21_600 },
      { id: "sample-3", username: "sample-admin", display_name: "Sample Admin", last_active: Date.now() - 7_200_000, credited_seconds: 14_400 },
    ],
    risky_cases: [{ id: "sample-case-1", user_id: "sample-1", username: "demo-builder", display_name: "Demo Builder", priority: 2, status: "needs_review", summary: "Imported time predates the first tracked session.", opened_at: Date.now() - 3_600_000 }],
  }
  const demoActivity: Activity[] = [
    { id: "sample-log-1", username: "sample-admin", kind: "Opened account review", occurred_at: new Date(Date.now() - 5 * 60_000).toISOString() },
    { id: "sample-log-2", username: "demo-builder", kind: "Synced 3 sessions", occurred_at: new Date(Date.now() - 24 * 60_000).toISOString() },
  ]
  const accountResult = demoMode ? active === "accounts" ? { ok: true as const, data: demoAccounts } : null : active === "accounts" ? await getJsonResult<Account[]>("/api/v1/admin/users") : null
  const insights = demoMode ? demoInsights : await getJson<AdminInsights>("/api/v1/admin/insights")
  const activity = demoMode ? active === "analytics" ? demoActivity : null : active === "analytics" ? await getJson<Activity[]>("/api/v1/admin/activity?limit=10") : null
  const sources = demoMode ? active === "analytics" ? [{ source: "github", visits: 14 }, { source: "slack", visits: 6 }] : null : active === "analytics" ? await getJson<{ source: string; visits: number }[]>("/api/v1/admin/stats-card-sources") : null
  const preInitReviews = demoMode ? active === "review" ? [] as PreInitEpisode[] : null : active === "review" ? await getJson<PreInitEpisode[]>("/api/v1/admin/pre-init-reviews") : null
  const metrics = [
    ["Accounts", insights?.users ?? 0, `${insights?.public_profiles ?? 0} public profiles`],
    ["Active this week", insights?.active_users_7d ?? 0, "Users with a tracked session"],
    ["Projects", insights?.projects ?? 0, "Across all accounts"],
    ["Sessions", insights?.episodes ?? 0, `${duration(insights?.credited_seconds ?? 0)} credited`],
    ["Resolution rate", `${((insights?.resolution_rate_permille ?? 0) / 10).toFixed(1)}%`, "Recent sessions"],
    ["Active installs", insights?.active_installations ?? 0, "CLI installations"],
    ["Failed batches", insights?.failed_batches ?? 0, "Needs review if non-zero"],
  ]
  return <section className="dashboard">
    <div className="dashboard-heading"><div><h1>Admin</h1>{demoMode && <p className="mt-2 max-w-3xl rounded-xl border border-amber-500/40 bg-amber-500/10 px-4 py-3 text-sm text-amber-200">Local demo admin · sample records only · changes are disabled.</p>}</div></div>
    <nav aria-label="Admin sections" className="mb-6 flex flex-wrap gap-2">
      {(["review", "accounts", "analytics"] as const).map(section => <a
        key={section}
        href={section === "review" ? "/admin" : `/admin?view=${section}`}
        aria-current={active === section ? "page" : undefined}
        className={`rounded-lg border px-4 py-2 text-sm capitalize ${active === section ? "bg-muted font-medium" : "text-muted-foreground hover:bg-muted"}`}
      >{section}</a>)}
      <a href="/admin/programs" className="rounded-lg border px-4 py-2 text-sm text-muted-foreground hover:bg-muted">YSWS programs</a>
      <a href="/admin/audit" className="rounded-lg border px-4 py-2 text-sm text-muted-foreground hover:bg-muted">Audit log</a>
    </nav>
    {active === "review" && <>
    <PreInitReview initialItems={preInitReviews ?? []} />

    <section className="mt-10"><div className="section-heading"><div><h2>Review queue</h2><p>The 10 highest-priority evidence cases. Findings require human review.</p></div></div><div className="review-table-wrap mt-3"><Table className="review-table"><TableHeader><TableRow><TableHead>Account</TableHead><TableHead>Evidence</TableHead><TableHead>Band</TableHead><TableHead>Priority</TableHead></TableRow></TableHeader><TableBody>{insights?.risky_cases.length ? insights.risky_cases.map((item) => <TableRow key={item.id}><TableCell><a className="underline underline-offset-4" href={`/admin/users/${encodeURIComponent(item.user_id)}`}>{item.display_name ?? item.username}</a></TableCell><TableCell>{item.summary}</TableCell><TableCell><Badge variant="secondary">{item.status}</Badge></TableCell><TableCell>{item.priority}</TableCell></TableRow>) : <TableRow><TableCell colSpan={4} className="admin-empty">No cases require review.</TableCell></TableRow>}</TableBody></Table></div></section>
    </>}
    {active === "accounts" && <section className="mt-10"><div className="section-heading"><div><h2>Accounts</h2><p>Search an account to inspect its projects and sessions. Only Admin Pro Max accounts can grant or remove admin access.</p></div></div><div className="mt-3"><AccountsTable accounts={accountResult?.ok ? accountResult.data : []} unavailable={accountResult && !accountResult.ok ? accountResult.status ?? 0 : null} canPromoteAdmin={!demoMode && Boolean(me.is_ultra_admin)} preview={demoMode} /></div></section>}

    {active === "analytics" && <>
    <div className="metrics-strip">{metrics.map(([label, value, note]) => <div key={String(label)}><span>{label}</span><strong>{value}</strong><small>{note}</small></div>)}</div>

    <section className="mt-10">
      <h2>Stats card referrals</h2>
      <p className="text-sm text-muted-foreground">Tagged profile visits in the past 30 days</p>
      {sources?.length ? <ul className="mt-3 space-y-3 rounded-xl border bg-card p-4">
        {sources.map(({ source, visits }) => <li key={source}>
          <div className="flex justify-between gap-2 text-sm"><span className="capitalize">{source === "github" ? "GitHub" : source}</span><span>{visits.toLocaleString()} visits</span></div>
          <div aria-hidden="true" className="mt-1 h-2 overflow-hidden rounded-full bg-muted">
            <div className="h-full bg-primary" style={{ width: `${visits / sources[0].visits * 100}%` }} />
          </div>
        </li>)}
      </ul> : <p className="mt-3 text-sm text-muted-foreground">{sources ? "No tagged visits yet." : "Referral data is unavailable."}</p>}
    </section>

    <section className="mt-10"><div className="section-heading"><div><h2>Last active</h2><p>The 10 most recently active accounts</p></div></div><div className="review-table-wrap mt-3"><Table className="review-table"><TableHeader><TableRow><TableHead>Account</TableHead><TableHead>Credited</TableHead><TableHead>Last active</TableHead></TableRow></TableHeader><TableBody>{insights?.recently_active.length ? insights.recently_active.map((account) => <TableRow key={account.id}><TableCell><a className="underline underline-offset-4" href={`/admin/users/${encodeURIComponent(account.id)}`}>{account.display_name ?? account.username}</a></TableCell><TableCell>{duration(account.credited_seconds)}</TableCell><TableCell>{account.last_active != null ? <LocalizedDateTime value={new Date(account.last_active).toISOString()} /> : "—"}</TableCell></TableRow>) : <TableRow><TableCell colSpan={3} className="admin-empty">No activity recorded.</TableCell></TableRow>}</TableBody></Table></div></section>


    <section className="mt-10"><div className="section-heading"><div><h2>Logs</h2><p>Most recent recorded activity</p></div></div><div className="mt-3"><SearchableRows label="Search logs" headers={["When", "Account", "Event"]} rows={(activity ?? []).map(item => ({
      id: item.id, search: `${item.username} ${item.kind} ${item.occurred_at}`,
      content: <><TableCell><LocalizedDateTime value={item.occurred_at} /></TableCell><TableCell>{item.username}</TableCell><TableCell>{item.kind}</TableCell></>,
    }))} /></div></section>

    <section className="mt-10">
      <div className="section-heading"><div><h2>Most used harnesses</h2><p>Derived from recorded sessions</p></div></div>
      <div className="mt-3 flex flex-wrap gap-2">{insights?.harnesses.length ? insights.harnesses.map((item) => <Badge key={item.harness} variant="secondary">{item.harness} · {item.sessions}</Badge>) : <span className="text-sm text-muted-foreground">No harnesses recorded yet.</span>}</div>
    </section>

    <section className="mt-10">
      <div className="section-heading"><div><h2>Projects</h2><p>Most recently active projects across every account</p></div></div>
      <div className="mt-3"><SearchableRows label="Search projects" headers={["Project", "Owner", "Sessions", "Credited", "Last active"]} rows={(insights?.projects_list ?? []).map(project => ({
        id: project.id, search: [project.name, project.username, project.display_name, ...(project.harnesses ?? [])].join(" "),
        content: <><TableCell className="font-medium">{project.name}{!!project.harnesses?.length && <div className="mt-1 flex flex-wrap gap-1">{project.harnesses.map((harness) => <Badge key={harness} variant="outline">{harness}</Badge>)}</div>}</TableCell><TableCell><a className="underline underline-offset-4" href={`/admin/users/${encodeURIComponent(project.owner_id)}`}>{project.display_name ?? project.username}</a></TableCell><TableCell>{project.episodes}</TableCell><TableCell>{duration(project.credited_seconds)}</TableCell><TableCell>{project.last_active != null ? <LocalizedDateTime value={new Date(project.last_active).toISOString()} /> : "—"}</TableCell></>,
      }))} /></div>
    </section>

    </>}
  </section>
}
