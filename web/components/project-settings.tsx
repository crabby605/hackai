"use client"

import { useState } from "react"
import { Button } from "@/components/ui/button"
import { Input } from "@/components/ui/input"
import { Sheet, SheetContent, SheetDescription, SheetFooter, SheetHeader, SheetTitle, SheetTrigger } from "@/components/ui/sheet"

export function ProjectSettings({ projectId, initialName, initialGitUrl, initialStatsShared }: { projectId: string; initialName: string; initialGitUrl: string | null; initialStatsShared: boolean | null }) {
  const [name, setName] = useState(initialName)
  const [gitUrl, setGitUrl] = useState(initialGitUrl ?? "")
  const initialSharing = initialStatsShared === null ? "profile" : initialStatsShared ? "include" : "exclude"
  const [statsSharing, setStatsSharing] = useState(initialSharing)
  const [status, setStatus] = useState("")
  const [saving, setSaving] = useState(false)
  async function save() {
    setSaving(true)
    setStatus("")
    try {
      const response = await fetch(`/api/v1/projects/${encodeURIComponent(projectId)}`, { method: "PATCH", credentials: "include", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ name, ...(gitUrl !== (initialGitUrl ?? "") ? { git_url: gitUrl } : {}), ...(statsSharing !== initialSharing ? { stats_sharing: statsSharing } : {}) }) })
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
    </label>{status && <p className="text-sm text-muted-foreground" role="status">{status}</p>}</div><SheetFooter><Button onClick={save} disabled={saving || !name.trim()}>{saving ? "Saving…" : "Save changes"}</Button></SheetFooter></SheetContent></Sheet>
}
