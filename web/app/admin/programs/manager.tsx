"use client"

import { useEffect, useState } from "react"
import Link from "next/link"
import { Badge } from "@/components/ui/badge"
import { Button } from "@/components/ui/button"
import { Card, CardContent } from "@/components/ui/card"
import { Input } from "@/components/ui/input"
import { NativeSelect, NativeSelectOption } from "@/components/ui/native-select"
import { LocalizedDateTime } from "@/components/localized-date-time"

type Program = { id: number; slug: string; name: string; available?: boolean; reviewers?: Reviewer[] }
type Reviewer = { id: number; username: string; display_name?: string | null; slack_id?: string | null }
type Project = { id: number; name: string; owner_id: number; username: string; ysws_program_id: number | null; ysws_review_opt_in: boolean; reviewers: Reviewer[] }
type State = { programs: Program[]; projects: Project[]; catalog_synced_at?: string | null; catalog_source?: string }

export function ProgramManager({ initial }: { initial: State | null }) {
  const [data, setData] = useState(initial)
  const [selectedProgram, setSelectedProgram] = useState<Record<number, string>>({})
  const [error, setError] = useState("")
  const [pending, setPending] = useState("")

  async function refresh(force = false) {
    const response = await fetch(`/api/v1/admin/ysws/programs${force ? "?refresh=true" : ""}`, { credentials: "include", cache: "no-store" })
    if (!response.ok) throw new Error("Could not load program access data.")
    setData(await response.json() as State)
  }

  useEffect(() => {
    if (!data) void refresh().catch(() => setError("Program access data is unavailable."))
    // Load once on initial mount; actions explicitly refresh after mutations.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [])

  async function mutate(key: string, path: string, method: string, body?: unknown, notFoundMessage?: string) {
    setPending(key); setError("")
    try {
      const response = await fetch(path, { method, credentials: "include", headers: body ? { "Content-Type": "application/json" } : undefined, body: body ? JSON.stringify(body) : undefined })
      if (!response.ok) throw new Error(response.status === 404 && notFoundMessage ? notFoundMessage : `Request failed (${response.status}).`)
      await refresh()
      return true
    } catch (cause) { setError(cause instanceof Error ? cause.message : "Request failed."); return false }
    finally { setPending("") }
  }

  const reviewers = (program: Program) => <Card size="sm"><CardContent className="flex flex-wrap items-center gap-2">
    <span className="text-sm font-medium">Reviewers</span>
    {program.reviewers?.map(reviewer => <Badge key={reviewer.id} variant="secondary">{reviewer.display_name || reviewer.username}{reviewer.slack_id ? ` · ${reviewer.slack_id}` : ""}<button type="button" className="ml-2" disabled={Boolean(pending)} aria-label={`Remove ${reviewer.username} as a ${program.name} reviewer`} onClick={() => void mutate(`reviewer-${program.id}`, `/api/v1/admin/ysws/programs/${program.id}/reviewers/${reviewer.id}`, "DELETE")}>×</button></Badge>)}
    {!program.reviewers?.length && <span className="text-sm text-muted-foreground">None yet</span>}
    <form className="ml-auto flex gap-2" onSubmit={async event => {
      event.preventDefault()
      const form = event.currentTarget
      const reviewer = String(new FormData(form).get("reviewer") ?? "").trim()
      if (reviewer && await mutate(`reviewer-${program.id}`, `/api/v1/admin/ysws/programs/${program.id}/reviewers`, "POST", { reviewer }, `No HackAI account matches “${reviewer}”. They need to sign in once first.`)) form.reset()
    }}><Input name="reviewer" required maxLength={128} placeholder="Slack ID or username" aria-label={`Add a reviewer to ${program.name}`} className="w-52" /><Button type="submit" variant="outline" size="sm" disabled={Boolean(pending)}>Add reviewer</Button></form>
  </CardContent></Card>

  if (!data) return error ? <p role="alert">{error}</p> : <p className="text-sm text-muted-foreground">Loading program access…</p>

  return <div className="space-y-6">
    <Card><CardContent className="flex flex-wrap items-center justify-between gap-3">
      <div><h2 className="font-semibold">Official YSWS program directory</h2><p className="text-sm text-muted-foreground">Program names sync from Hack Club’s shared directory. Projects stay linked when the directory refreshes.</p>{data.catalog_synced_at && <p className="mt-1 text-xs text-muted-foreground">Last refreshed <LocalizedDateTime value={data.catalog_synced_at} /></p>}</div>
      <Button variant="outline" disabled={Boolean(pending)} onClick={() => void refresh(true).catch(() => setError("Could not refresh the program directory."))}>Refresh directory</Button>
    </CardContent></Card>

    {error && <p className="text-sm text-destructive" role="alert">{error}</p>}
    {data.programs.filter(program => program.available !== false).map(program => <section key={program.id} className="space-y-3">
      <div><h2 className="text-xl font-semibold">{program.name}{program.available === false && <Badge variant="outline" className="ml-2">No longer listed</Badge>}</h2><p className="text-xs text-muted-foreground">/{program.slug}</p></div>
      {reviewers(program)}
      {data.projects.filter(project => project.ysws_program_id === program.id).map(project => <Card key={project.id} size="sm"><CardContent className="space-y-3">
        <div className="flex flex-wrap items-center justify-between gap-3"><div><Link className="font-medium underline underline-offset-4" href={`/projects/${project.id}`}>{project.name}</Link><p className="text-xs text-muted-foreground">@{project.username} · {project.ysws_review_opt_in ? "owner opted in" : "waiting for owner consent"}</p></div>
          <div className="flex flex-wrap items-center gap-2"><NativeSelect aria-label={`Program for ${project.name}`} value={selectedProgram[project.id] ?? String(project.ysws_program_id)} onChange={event => setSelectedProgram(current => ({ ...current, [project.id]: event.target.value }))} size="sm"><NativeSelectOption value="">No program</NativeSelectOption>{data.programs.filter(option => option.available !== false || option.id === program.id).map(option => <NativeSelectOption key={option.id} value={String(option.id)}>{option.name}</NativeSelectOption>)}</NativeSelect><Button variant="outline" size="sm" disabled={Boolean(pending) || selectedProgram[project.id] === undefined || selectedProgram[project.id] === String(project.ysws_program_id)} onClick={() => void mutate(`project-${project.id}`, `/api/v1/admin/projects/${project.id}/ysws-program`, "PUT", { program_id: selectedProgram[project.id] ? Number(selectedProgram[project.id]) : null })}>Save program</Button></div>
        </div>
        {project.reviewers.length > 0 && <div className="flex flex-wrap items-center gap-2"><span className="text-xs text-muted-foreground">This project only:</span>{project.reviewers.map(reviewer => <Badge key={reviewer.id} variant="secondary">{reviewer.display_name || reviewer.username}<button className="ml-2" aria-label={`Remove ${reviewer.username} as reviewer`} onClick={() => void mutate(`remove-${project.id}-${reviewer.id}`, `/api/v1/admin/ysws/programs/${program.id}/projects/${project.id}/reviewers/${reviewer.id}`, "DELETE")}>×</button></Badge>)}
        </div>}
        <div className="flex flex-wrap gap-3 border-t pt-3 text-sm"><Link className="underline underline-offset-4" href={`/admin/users/${project.owner_id}`}>Open owner account</Link><Link className="underline underline-offset-4" href={`/disputes?project_id=${project.id}&new=1`}>Open discussion</Link></div>
      </CardContent></Card>)}
      {data.projects.every(project => project.ysws_program_id !== program.id) && <p className="text-sm text-muted-foreground">No projects assigned yet.</p>}
    </section>)}

    {data.programs.some(program => program.available === false) && <details className="rounded-2xl border p-4"><summary className="cursor-pointer text-lg font-semibold">Archived YSWS programs</summary><div className="mt-4 space-y-4">{data.programs.filter(program => program.available === false).map(program => <section key={program.id} className="space-y-2"><h3 className="font-semibold">{program.name}</h3><p className="text-xs text-muted-foreground">/{program.slug} · no longer active in the official directory</p>{reviewers(program)}{data.projects.filter(project => project.ysws_program_id === program.id).map(project => <Card key={project.id} size="sm"><CardContent className="flex flex-wrap items-center justify-between gap-3"><div><b>{project.name}</b><p className="text-xs text-muted-foreground">@{project.username}</p></div><Link className="text-sm underline underline-offset-4" href={`/disputes?project_id=${project.id}&new=1`}>Open discussion</Link></CardContent></Card>)}</section>)}</div></details>}

    <section className="space-y-3"><h2 className="text-xl font-semibold">Unassigned projects</h2>{data.projects.filter(project => project.ysws_program_id == null).map(project => <Card key={project.id} size="sm"><CardContent className="flex flex-wrap items-center justify-between gap-3"><div><b>{project.name}</b><p className="text-xs text-muted-foreground">@{project.username}</p><div className="mt-2 flex gap-3 text-sm"><Link className="underline underline-offset-4" href={`/projects/${project.id}`}>Open project</Link><Link className="underline underline-offset-4" href={`/admin/users/${project.owner_id}`}>Open account</Link><Link className="underline underline-offset-4" href={`/disputes?project_id=${project.id}&new=1`}>Open discussion</Link></div></div><div className="flex items-center gap-2"><NativeSelect aria-label={`Assign ${project.name} to a YSWS program`} value={selectedProgram[project.id] ?? ""} onChange={event => setSelectedProgram(current => ({ ...current, [project.id]: event.target.value }))} size="sm"><NativeSelectOption value="">Choose program</NativeSelectOption>{data.programs.filter(option => option.available !== false).map(option => <NativeSelectOption key={option.id} value={String(option.id)}>{option.name}</NativeSelectOption>)}</NativeSelect><Button variant="outline" size="sm" disabled={!selectedProgram[project.id] || pending === `project-${project.id}`} onClick={() => void mutate(`project-${project.id}`, `/api/v1/admin/projects/${project.id}/ysws-program`, "PUT", { program_id: Number(selectedProgram[project.id]) })}>Assign</Button></div></CardContent></Card>)}</section>
  </div>
}
