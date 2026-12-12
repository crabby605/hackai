"use client"

import { useEffect, useState } from "react"
import { Button } from "@/components/ui/button"
import { Input } from "@/components/ui/input"
import { Sheet, SheetContent, SheetDescription, SheetFooter, SheetHeader, SheetTitle, SheetTrigger } from "@/components/ui/sheet"

type Program = { id: number; name: string; slug: string }

export function ProjectSettings({ projectId, initialName, initialGitUrl, initialStatsShared, yswsProgram, initialYswsProgramId = null, initialYswsOptIn = false }: { projectId: string; initialName: string; initialGitUrl: string | null; initialStatsShared: boolean | null; yswsProgram?: string | null; initialYswsProgramId?: number | null; initialYswsOptIn?: boolean }) {
  const [name, setName] = useState(initialName)
  const [gitUrl, setGitUrl] = useState(initialGitUrl ?? "")
  const initialSharing = initialStatsShared === null ? "profile" : initialStatsShared ? "include" : "exclude"
  const [statsSharing, setStatsSharing] = useState(initialSharing)
  const [yswsOptIn, setYswsOptIn] = useState(initialYswsOptIn)
  const [programId, setProgramId] = useState(initialYswsProgramId == null ? "" : String(initialYswsProgramId))
  const [programs, setPrograms] = useState<Program[]>([])
  const [catalogState, setCatalogState] = useState<"loading" | "ready" | "unavailable">("loading")
  const [status, setStatus] = useState("")
  const [saving, setSaving] = useState(false)
  useEffect(() => {
    const controller = new AbortController()
    void fetch("/api/v1/ysws/program-catalog", { credentials: "include", signal: controller.signal })
      .then(async response => {
        if (!response.ok) throw new Error("Catalog unavailable")
        const items: Program[] = await response.json()
        if (!controller.signal.aborted) {
          setPrograms(items)
          setCatalogState("ready")
        }
      })
      .catch(() => {
        if (!controller.signal.aborted) setCatalogState("unavailable")
      })
    return () => controller.abort()
  }, [])
  async function save() {
    setSaving(true)
    setStatus("")
    try {
      const response = await fetch(`/api/v1/projects/${encodeURIComponent(projectId)}`, { method: "PATCH", credentials: "include", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ name, ...(gitUrl !== (initialGitUrl ?? "") ? { git_url: gitUrl } : {}), ...(statsSharing !== initialSharing ? { stats_sharing: statsSharing } : {}), ...(programId !== (initialYswsProgramId == null ? "" : String(initialYswsProgramId)) ? { ysws_program_id: programId ? Number(programId) : null, ysws_review_opt_in: false } : (yswsOptIn !== initialYswsOptIn ? { ysws_review_opt_in: yswsOptIn } : {})) }) })
      if (!response.ok) throw new Error("save failed")
      setStatus("Saved. Refreshing project…")
      window.location.reload()
    } catch { setStatus("Couldn’t save the project. Use a valid HTTP(S) Git URL and try again.") } finally { setSaving(false) }
  }
  return <Sheet><SheetTrigger render={<Button variant="outline" size="sm" />}>Edit project</SheetTrigger><SheetContent><SheetHeader><SheetTitle>Edit project</SheetTitle><SheetDescription>Update the project name, Git remote, and sharing settings.</SheetDescription></SheetHeader><div className="grid gap-4 px-4"><label className="grid gap-2 text-sm font-medium" htmlFor="project-name">Project name<Input id="project-name" value={name} onChange={(event) => setName(event.target.value)} maxLength={128} /></label><label className="grid gap-2 text-sm font-medium" htmlFor="project-git-url">Git URL<Input id="project-git-url" value={gitUrl} onChange={(event) => setGitUrl(event.target.value)} placeholder="https://github.com/owner/repository" type="url" maxLength={2048} /></label>
    <label className="grid gap-2 text-sm font-medium">
      Public stats card
      <select className="rounded-md border bg-background px-2 py-1" value={statsSharing} onChange={event => setStatsSharing(event.target.value)}>
        <option value="profile">Follow profile visibility</option>
        <option value="include">Always include</option>
        <option value="exclude">Always exclude</option>
      </select>
      <span className="text-muted-foreground">Shares credited time and session count. Always include shares these totals even when your profile is private.</span>
    </label>
    <label className="grid gap-2 text-sm font-medium" htmlFor="project-ysws-program">YSWS program<select id="project-ysws-program" disabled={catalogState !== "ready"} className="rounded-md border bg-background px-2 py-2" value={programId} onChange={event => { setProgramId(event.target.value); if (event.target.value !== (initialYswsProgramId == null ? "" : String(initialYswsProgramId))) setYswsOptIn(false) }}><option value="">No program</option>{initialYswsProgramId != null && !programs.some(program => program.id === initialYswsProgramId) && <option value={initialYswsProgramId}>{yswsProgram ?? "Current program"}</option>}{programs.map(program => <option key={program.id} value={String(program.id)}>{program.name}</option>)}</select><span className="text-xs text-muted-foreground">{catalogState === "loading" ? "Loading programs…" : catalogState === "unavailable" ? "The program directory is unavailable. Reload the page to try again." : "Changing programs clears reviewer assignments. You can opt in again after saving."}</span></label>
    {(programId || yswsProgram) && <label className="flex items-start gap-3 rounded-lg border p-3 text-sm"><input type="checkbox" checked={yswsOptIn} disabled={programId !== (initialYswsProgramId == null ? "" : String(initialYswsProgramId))} onChange={event => setYswsOptIn(event.target.checked)} className="mt-1" /><span><b>Share with {programs.find(program => String(program.id) === programId)?.name ?? yswsProgram} reviewers</b><span className="mt-1 block text-muted-foreground">Share this project’s derived session times and review summaries with reviewers assigned to this project. Prompts, code, file paths, and tool output are not shared. You can turn this off any time.</span></span></label>}
    {status && <p className="text-sm text-muted-foreground" role="status">{status}</p>}</div><SheetFooter><Button onClick={save} disabled={saving || !name.trim()}>{saving ? "Saving…" : "Save changes"}</Button></SheetFooter></SheetContent></Sheet>
}
