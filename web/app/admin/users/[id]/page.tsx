import { SearchableRows } from "@/components/searchable-rows"
import { ProjectFeedback, type ProjectFeedbackItem } from "@/components/project-feedback"
import { ReviewTime, ReviewTimes } from "./review-time"
import { HardwareBan } from "./hardware-ban"
import { notFound } from "next/navigation"
import { getJson, getJsonResult } from "@/app/lib/api"
import { Avatar, AvatarFallback, AvatarImage } from "@/components/ui/avatar"
import { buttonVariants } from "@/components/ui/button"
import { Accordion, AccordionContent, AccordionItem, AccordionTrigger } from "@/components/ui/accordion"
import { FraudReviewControl } from "./fraud-review-control"
import { Card, CardContent } from "@/components/ui/card"
import { cn } from "@/lib/utils"
import { DashboardUsageOverview } from "@/components/dashboard-usage-overview"
import type { DashboardUsage } from "@/app/lib/dashboard-usage"
import { transcriptLabel } from "@/app/lib/transcript-codes"
import { RaiseDisputeButton } from "./raise-dispute-button"

type RiskReview = { tier: string; review_score?: number; admin_decision?: string | null; admin_decision_by?: number | null; admin_decided_at?: string | null; findings: { code: string; reviewer_guidance: string }[] }
type Me = { is_admin: boolean; is_ultra_admin?: boolean }
type Project = { id: string; name: string; ysws_program?: string | null; episodes: number; credited_seconds: number }
type Episode = {
  id: string; batch_id: string; project_id: string; harness: string | null; started_at: number; ended_at: number
  attempts: number; resolved: number; credited_seconds: number; claimed_seconds: number; outcome_factor_permille: number; human_edit_seconds: number; agent_edit_seconds: number
  evidence_ids_json: string; formula_version: number
  batch_status: string; batch_bytes: number; batch_received_at: number
}
type Commit = {
  sha: string; repository: string; github_url: string; github_public: boolean | null
  claimed_committed_at: number | null; github_observed_at: number | null; submitted_at: number | null
  files_changed: number; lines_added: number; lines_deleted: number
  outcome_factor_permille: number | null; github_gate_reason: string | null
}
type Account = {
  username: string; display_name: string | null; avatar_url: string | null; country_code: string | null; profile_public: boolean
  hardware_hashes?: { kind: string; sha256_hash: string; banned: boolean; last_seen_at: string | null }[]
  projects: Project[]; episodes: Episode[]; commits: Commit[]; installations: { id: string }[]
}
type EvidenceBundle = { bundle_id: string; processor_version: string; formula_version: string; received_at: string; event_count: number; preview_approved: boolean }
type AdminUnderstanding = {
  understanding: { turns_observed: number; high_information_turns: number; verified_green_turns: number; red_verification_turns: number; recovery_loop_or_tool_error_turns: number; scope: string }
  turns: { episode_id: string; turn: number; user_act: string | number; new_information: string | number; agent_state: string | number; verification: string | number; reason_codes: string[] }[]
}

function jsonList(value: string) {
  try {
    const parsed: unknown = JSON.parse(value)
    return Array.isArray(parsed) ? parsed.filter((item): item is string => typeof item === "string") : []
  } catch { return [] }
}

function duration(milliseconds: number) {
  const seconds = Math.max(0, Math.floor(milliseconds / 1000))
  const hours = Math.floor(seconds / 3600); const minutes = Math.floor((seconds % 3600) / 60); const rest = seconds % 60
  return hours ? `${hours}h ${minutes}m ${rest}s` : minutes ? `${minutes}m ${rest}s` : `${rest}s`
}

function Cell({ label, children }: { label: string; children: React.ReactNode }) {
  return <div><div className="item-meta">{label}</div><div style={{ overflowWrap: "anywhere" }}>{children}</div></div>
}

export default async function AccountReview({ params, searchParams }: { params: Promise<{ id: string }>; searchParams: Promise<{ view?: string }> }) {
  const me = await getJson<Me>("/api/v1/me")
  if (!me?.is_admin && !me?.is_ultra_admin) notFound()
  const { id } = await params
  const { view } = await searchParams
  const active = view === "sessions" || view === "evidence" || view === "workspace" ? view : "overview"
  const [accountResult, bundles, understanding, risk, feedback, workspace] = await Promise.all([
    getJsonResult<Account>(`/api/v1/admin/users/${encodeURIComponent(id)}`),
    active === "evidence" ? getJson<EvidenceBundle[]>(`/api/v1/admin/users/${encodeURIComponent(id)}/evidence-bundles`) : null,
    active === "sessions" ? getJson<AdminUnderstanding>(`/api/v1/admin/users/${encodeURIComponent(id)}/understanding`) : null,
    active === "overview" ? getJson<RiskReview>(`/api/v1/admin/users/${encodeURIComponent(id)}/risk-findings`) : null,
    active === "sessions" ? getJson<ProjectFeedbackItem[]>(`/api/v1/admin/users/${encodeURIComponent(id)}/feedback`) : null,
    active === "workspace" ? getJson<DashboardUsage>(`/api/v1/dashboard/usage?user_id=${encodeURIComponent(id)}&from_ms=${Date.now() - 7 * 86_400_000}&to_ms=${Date.now()}`) : null,
  ])
  if (!accountResult.ok) {
    if (accountResult.status === 404) notFound()
    return <section className="account-error-page">
      <div className="account-error-content">
        <a className={cn(buttonVariants({ variant: "outline" }))} href="/admin?view=accounts">← All accounts</a>
        <div className="state-card"><p className="eyebrow">Account review</p><h1>Could not open<br /><em>this account.</em></h1><p>The account review request failed{accountResult.status ? ` (HTTP ${accountResult.status})` : " because the server could not be reached"}. Try again in a moment.</p><a className={cn(buttonVariants())} href={`/admin/users/${encodeURIComponent(id)}`}>Try again <span>→</span></a></div>
      </div>
    </section>
  }
  const account = accountResult.data

  return <section className="dashboard mx-auto w-full min-w-0 max-w-[1440px] overflow-x-hidden px-4">
    <a className={cn(buttonVariants({ variant: "outline" }))} href="/admin">← All accounts</a>
    <div className="dashboard-heading" style={{ marginTop: "1.5rem" }}><div><p className="eyebrow">Account review</p><h1>{account.display_name ?? account.username}<br /><em>@{account.username}</em></h1><p className="heading-copy">{account.profile_public ? "Public" : "Private"} · {account.country_code ?? "—"} · {account.installations.length} installation(s)</p></div><Avatar className="profile-avatar" aria-label={`${account.username}'s profile image`}><AvatarFallback>{(account.display_name ?? account.username).slice(0, 2).toUpperCase()}</AvatarFallback>{account.avatar_url && <AvatarImage src={account.avatar_url} alt="" referrerPolicy="no-referrer" />}</Avatar></div>

    <nav aria-label="Account review sections" className="my-6 flex flex-wrap gap-2">
      {(["overview", "workspace", "sessions", "evidence"] as const).map(section => <a
        key={section}
        href={section === "overview" ? `/admin/users/${encodeURIComponent(id)}` : `?view=${section}`}
        aria-current={active === section ? "page" : undefined}
        className={`rounded-lg border px-4 py-2 text-sm capitalize ${active === section ? "bg-muted font-medium" : "text-muted-foreground hover:bg-muted"}`}
      >{section}</a>)}
    </nav>
    <ReviewTimes accountId={id}>
    {active === "workspace" && <>
      <Card size="sm" className="mb-5 border-dashed"><CardContent className="text-sm text-muted-foreground">Read-only workspace view for {account.display_name ?? account.username}. You are viewing their dashboard data with admin access; this does not start a user session.</CardContent></Card>
      {workspace ? <DashboardUsageOverview initial={workspace} syncLabel="Read-only admin view" targetUserId={Number(id)} /> : <p className="text-sm text-muted-foreground">Workspace activity is unavailable.</p>}
    </>}
    {active === "overview" && <>
    <h2 className="mt-6">Integrity review</h2>
    <Card size="sm"><CardContent>
      {risk?.review_score == null ? <p>Review score unavailable.</p> : <>
        <p><strong>{risk.findings.length === 0 ? "No automated findings" : `${risk.findings.length} automated finding${risk.findings.length === 1 ? "" : "s"}`}</strong></p>
        <p className="text-sm text-muted-foreground">Automated signals are review prompts, not a fraud verdict. Not reviewing sessions is not a fraud signal. Only an explicit admin decision below records a fraud determination.</p>
        {risk.findings.length > 0 && <details className="my-3">
          <summary className="cursor-pointer text-sm font-medium">View findings</summary>
          <ul className="mt-2 list-disc space-y-2 pl-5 text-sm text-muted-foreground">
            {risk.findings.map((finding) => <li key={finding.code}>{finding.reviewer_guidance}</li>)}
          </ul>
        </details>}
        <FraudReviewControl userId={id} initialDecision={risk.admin_decision ?? null} initialAdminId={risk.admin_decision_by ?? null} initialDecidedAt={risk.admin_decided_at ?? null} />
      </>}
    </CardContent></Card>

    <h2>Projects</h2>
    <div className="space-y-2">{account.projects.length ? account.projects.map((project) => <Card key={project.id} size="sm"><CardContent className="flex flex-wrap items-center justify-between gap-4"><div><div className="font-semibold">{project.name}</div><div className="text-xs text-muted-foreground">{project.ysws_program ? `Submitting to ${project.ysws_program}` : "No YSWS program selected"} · Derived activity summary</div></div><div className="flex flex-wrap items-center gap-3"><div className="text-sm font-medium">{project.episodes} episodes · {Math.round(project.credited_seconds / 60)} min</div><RaiseDisputeButton projectId={project.id} projectName={project.name} programName={project.ysws_program ?? null} /></div></CardContent></Card>) : <p className="text-sm text-muted-foreground">No projects recorded.</p>}</div>

    </>}
    {active === "sessions" && <>
    {feedback?.length ? <ProjectFeedback items={feedback} renderTime={value => <ReviewTime value={value} />} /> : <p className="item-meta mt-4">{feedback ? "No synced agent feedback." : "Agent feedback is unavailable."}</p>}
    <h2 style={{ marginTop: "2rem" }}>Internal collaboration understanding</h2>

    {understanding ? <>
      <div className="grid min-w-0 gap-3 sm:grid-cols-2 lg:grid-cols-4">
        {[
          ["High information", understanding.understanding.high_information_turns, "bg-violet-500"],
          ["Verified", understanding.understanding.verified_green_turns, "bg-emerald-500"],
          ["Needs review", understanding.understanding.red_verification_turns, "bg-rose-500"],
          ["Recovery / tool errors", understanding.understanding.recovery_loop_or_tool_error_turns, "bg-amber-500"],
        ].map(([label, value, color]) => <Card key={label} size="sm"><CardContent className="min-w-0"><div className="flex items-baseline justify-between gap-2"><b className="text-xl">{value}</b><span className="truncate text-xs text-muted-foreground">{label}</span></div><div className="mt-3 h-2 overflow-hidden rounded-full bg-muted"><div className={`h-full ${color}`} style={{ width: `${understanding.understanding.turns_observed ? Math.max(2, Number(value) / understanding.understanding.turns_observed * 100) : 0}%` }} /></div></CardContent></Card>)}
      </div>
      <details className="mt-3 rounded-xl border bg-card">
        <summary className="cursor-pointer list-none px-4 py-3 font-medium">Explore classified turns <span className="text-sm text-muted-foreground">· {understanding.understanding.turns_observed.toLocaleString()} total</span></summary>
        <div className="max-h-[32rem] min-w-0 overflow-y-auto border-t">
          {understanding.turns.map((turn) => <article key={`${turn.episode_id}-${turn.turn}`} className="grid min-w-0 gap-1 border-b px-4 py-3 last:border-0 sm:grid-cols-[minmax(8rem,0.7fr)_minmax(0,2fr)]">
            <strong className="text-sm">Episode {turn.episode_id} · turn {turn.turn}</strong>
            <div className="min-w-0"><p className="break-words text-sm">{transcriptLabel("user_act", turn.user_act)} <span className="text-muted-foreground">→</span> {transcriptLabel("agent_state", turn.agent_state)} <span className="text-muted-foreground">→</span> {transcriptLabel("verification", turn.verification)}</p><p className="mt-1 break-words text-xs text-muted-foreground">Information: {transcriptLabel("new_information", turn.new_information)} · Signals: {turn.reason_codes.join(", ") || "none"}</p></div>
          </article>)}
        </div>
      </details>
    </> : <p className="text-sm text-muted-foreground">No derived turn classifications have been synced yet.</p>}

    <h2 style={{ marginTop: "2rem" }}>Recorded episode review</h2>

    {account.episodes.length ? <Accordion defaultValue={[]} multiple><SearchableRows label="Search episodes" rows={account.episodes.map((episode) => {
      const evidence = jsonList(episode.evidence_ids_json)
      return { id: episode.id, search: [episode.id, episode.project_id, episode.harness, episode.resolved ? "resolved" : "unresolved"].join(" "),
        content: <AccordionItem value={episode.id}>
        <AccordionTrigger className="px-4 hover:no-underline">
          <span><strong>Episode {episode.id}</strong><br /><span className="item-meta"><ReviewTime value={episode.started_at} /> · {duration(episode.ended_at - episode.started_at)} · {episode.resolved ? "Resolved" : "Unresolved"}</span></span>
          <span className="item-value">{episode.attempts} pass{episode.attempts === 1 ? "" : "es"}</span>
        </AccordionTrigger>
        <AccordionContent className="border-t px-4 pt-4">
        <div style={{ display: "grid", gap: "1rem" }}>
          <div style={{ display: "grid", gridTemplateColumns: "repeat(auto-fit, minmax(170px, 1fr))", gap: "1rem" }}>
            <Cell label="Session duration">{duration(episode.ended_at - episode.started_at)}</Cell>
            <Cell label="Attempts / outcome">{episode.attempts} / {episode.resolved ? "resolved" : "unresolved"}</Cell>
            <Cell label="Human / agent work">{duration(episode.human_edit_seconds * 1000)} / {duration(episode.agent_edit_seconds * 1000)}</Cell>
            <Cell label="Credited time">{duration(episode.credited_seconds * 1000)}{episode.outcome_factor_permille < 1000 ? ` (claimed ${duration(episode.claimed_seconds * 1000)}; O=${episode.outcome_factor_permille})` : ""}</Cell>
            <Cell label="Derived evidence records">{evidence.length}</Cell>
          </div>
          <div style={{ display: "grid", gridTemplateColumns: "repeat(auto-fit, minmax(230px, 1fr))", gap: "1rem" }}>
            <Cell label="Started / ended"><ReviewTime value={episode.started_at} /><br /><ReviewTime value={episode.ended_at} /></Cell>
            <Cell label="Harness">{episode.harness ?? "Not recorded"}</Cell>
            <Cell label="Project ID"><code>{episode.project_id}</code></Cell>
            <Cell label="Batch / ingestion"><code>{episode.batch_id}</code><br />{episode.batch_status} · {episode.batch_bytes.toLocaleString()} bytes · received <ReviewTime value={episode.batch_received_at} /></Cell>
            <Cell label="Formula version">v{episode.formula_version}</Cell>
          </div>
          <Cell label="Evidence references">{evidence.length ? "Derived evidence is available for the episode." : "No derived evidence records were uploaded."}</Cell>
        </div>
        </AccordionContent>
      </AccordionItem> }
    })} /></Accordion> : <Card><CardContent><p className="text-sm text-muted-foreground">No episodes recorded.</p></CardContent></Card>}
    </>}
    {active === "evidence" && <>
    <h2 style={{ marginTop: "2rem" }}>Claimed commits / GitHub observation</h2>
    <p className="heading-copy">Commit times and diff counts are client claims. O=1000 only when the server observes a public repository and the submitted HEAD on GitHub; other historical commits remain claims.</p>
    {account.commits.length ? <div className="space-y-2">{account.commits.map((commit) => <Card key={`${commit.repository}:${commit.sha}`} size="sm"><CardContent className="flex flex-wrap items-center justify-between gap-3"><div><a className="font-mono text-sm font-semibold underline" href={commit.github_url} target="_blank" rel="noreferrer">{commit.sha.slice(0, 12)}</a><div className="text-xs text-muted-foreground">{commit.repository} · {commit.files_changed} files · +{commit.lines_added} / −{commit.lines_deleted}{commit.claimed_committed_at ? ` · claimed $<ReviewTime value={commit.claimed_committed_at} />` : ""}</div></div><div className="text-right text-sm"><div>{commit.outcome_factor_permille === null ? "Not a submitted HEAD" : `O=${commit.outcome_factor_permille} · ${commit.github_gate_reason ?? "unverified"}`}</div><div className="text-xs text-muted-foreground">{commit.github_observed_at ? `GitHub observed $<ReviewTime value={commit.github_observed_at} />` : "No successful GitHub HEAD observation"}</div></div></CardContent></Card>)}</div> : <p className="text-sm text-muted-foreground">No commit claims recorded.</p>}

    <h2 style={{ marginTop: "2rem" }}>Opt-in evidence exports</h2>

    {bundles?.length ? <div className="space-y-2">{bundles.map((bundle) => <Card key={bundle.bundle_id} size="sm"><CardContent className="flex flex-wrap items-center justify-between gap-3"><div><div className="font-semibold">{bundle.event_count} derived event{bundle.event_count === 1 ? "" : "s"}</div><div className="text-xs text-muted-foreground">Received <ReviewTime value={bundle.received_at} /> · processor {bundle.processor_version} · formula {bundle.formula_version}</div></div><a className="text-sm font-medium underline" href={`/admin/users/${encodeURIComponent(id)}/evidence/${encodeURIComponent(bundle.bundle_id)}`}>Verify evidence</a></CardContent></Card>)}</div> : <p className="text-sm text-muted-foreground">No opt-in evidence exports recorded.</p>}

    <h2 style={{ marginTop: "2rem" }}>Observed device identifiers</h2>
    <p className="heading-copy">Each row is one hashed identifier type reported by a CLI installation. Fingerprint and serial number rows are not separate device counts.</p>
    <div className="space-y-2">{account.hardware_hashes?.length ? account.hardware_hashes.map(device => <Card key={`${device.kind}:${device.sha256_hash}`} size="sm"><CardContent className="flex flex-wrap items-center justify-between gap-3">
      <div><div>{device.kind.replaceAll("_", " ")} · {device.banned ? "Flagged for review" : "No review flag"}</div><code title={device.sha256_hash}>{device.sha256_hash.slice(0, 16)}…</code>{device.last_seen_at && <div className="item-meta">Last seen <ReviewTime value={device.last_seen_at} /></div>}</div>
      <HardwareBan hash={device.sha256_hash} banned={device.banned} />
    </CardContent></Card>) : <p className="text-sm text-muted-foreground">No device fingerprints have synced.</p>}</div>

    </>}
    </ReviewTimes>
  </section>
}
