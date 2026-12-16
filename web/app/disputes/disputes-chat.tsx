"use client"

import { LocalizedDateTime } from "@/components/localized-date-time"
import { useCallback, useEffect, useMemo, useRef, useState } from "react"
import { Check, MessageSquareText, Plus, Send } from "lucide-react"
import { Badge } from "@/components/ui/badge"
import { Button } from "@/components/ui/button"
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card"
import { Input } from "@/components/ui/input"
import { Skeleton } from "@/components/ui/skeleton"
import { Textarea } from "@/components/ui/textarea"

export type Dispute = {
  id: number
  project_id: number
  project_name: string
  program_name: string | null
  owner_username: string
  subject: string
  status: "waiting_on_builder" | "waiting_on_reviewer" | "resolved"
  updated_at: string
  latest_message: string | null
  latest_author_username: string | null
  is_owner: boolean
}
export type DisputeProject = { id: number; name: string; program_name: string | null; owner_username: string; is_owner: boolean; can_start_discussion?: boolean }
type Message = { id: number; author_id: number; author_username: string; body: string; created_at: string; mine: boolean }

function statusLabel(status: Dispute["status"], isOwner: boolean) {
  if (status === "resolved") return "Resolved"
  if (status === "waiting_on_builder") return isOwner ? "Your reply needed" : "Waiting on builder"
  return isOwner ? "Waiting on reviewer" : "Your reply needed"
}

export function DisputesChat({ initialDisputes, projects, initialMessages = [], demoMode = false, isAdmin = false, canStartDiscussion = false, initialProjectId, initialNew = false, unavailable }: { initialDisputes: Dispute[]; projects: DisputeProject[]; initialMessages?: Message[]; demoMode?: boolean; isAdmin?: boolean; canStartDiscussion?: boolean; initialProjectId?: number; initialNew?: boolean; unavailable: boolean }) {
  const [items, setItems] = useState(initialDisputes)
  const [selectedId, setSelectedId] = useState<number | null>(initialDisputes[0]?.id ?? null)
  const [thread, setThread] = useState<{ id: number; messages: Message[]; failed: boolean } | null>(null)
  const messageRequest = useRef<AbortController | null>(null)
  const demoThread = demoMode && selectedId != null
    ? { id: selectedId, messages: selectedId === initialDisputes[0]?.id ? initialMessages : [], failed: false }
    : null
  const activeThread = demoMode ? demoThread : thread
  const messages = activeThread?.id === selectedId ? activeThread.messages : []
  const [draft, setDraft] = useState("")
  const [subject, setSubject] = useState("")
  const startProject = projects.find(project => project.id === initialProjectId && (isAdmin || project.can_start_discussion)) ?? projects.find(project => isAdmin || project.can_start_discussion)
  const [opening, setOpening] = useState(initialNew && canStartDiscussion && !demoMode)
  const [ownerUsername, setOwnerUsername] = useState(startProject?.owner_username ?? "")
  const [programName, setProgramName] = useState(startProject?.program_name ?? "")
  const [projectId, setProjectId] = useState(String(startProject?.id ?? ""))
  const [newMessage, setNewMessage] = useState("")
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState("")
  const selected = useMemo(() => items.find(item => item.id === selectedId) ?? null, [items, selectedId])

  const refreshItems = useCallback(async () => {
    if (demoMode) return
    try {
      const response = await fetch("/api/v1/disputes", { credentials: "include", cache: "no-store" })
      if (response.ok) setItems(await response.json() as Dispute[])
    } catch { /* Keep the current conversation visible during brief network loss. */ }
  }, [demoMode])

  const refreshMessages = useCallback(async (id: number) => {
    if (demoMode) return
    messageRequest.current?.abort()
    const controller = new AbortController()
    messageRequest.current = controller
    try {
      const response = await fetch(`/api/v1/disputes/${id}/messages`, { credentials: "include", cache: "no-store", signal: controller.signal })
      if (!response.ok) throw new Error("Could not load conversation")
      const messages = await response.json() as Message[]
      if (!controller.signal.aborted) setThread({ id, messages, failed: false })
    } catch {
      if (!controller.signal.aborted) setThread({ id, messages: [], failed: true })
    }
  }, [demoMode])

  useEffect(() => { if (demoMode) return; const timer = window.setInterval(() => { void refreshItems() }, 15000); return () => window.clearInterval(timer) }, [demoMode, refreshItems])
  useEffect(() => {
    if (!selectedId) return
    // This starts an async fetch; its state updates happen only after the response.
    // eslint-disable-next-line react-hooks/set-state-in-effect
    void refreshMessages(selectedId)
    const timer = window.setInterval(() => { void refreshMessages(selectedId) }, 10000)
    return () => { window.clearInterval(timer); messageRequest.current?.abort() }
  }, [selectedId, refreshMessages])

  async function createDispute(event: React.FormEvent<HTMLFormElement>) {
    event.preventDefault()
    setBusy(true); setError("")
    try {
      const response = await fetch("/api/v1/disputes", { method: "POST", credentials: "include", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ project_id: Number(projectId), subject, message: draft }) })
      if (!response.ok) throw new Error(response.status === 403 ? "Only an admin or reviewer assigned to this shared project can start a discussion." : "Could not start the discussion. Check the subject and message.")
      const body = await response.json() as { id: number }
      setOpening(false); setSubject(""); setDraft(""); setSelectedId(body.id)
      await refreshItems()
    } catch (cause) { setError(cause instanceof Error ? cause.message : "Could not start the discussion.") }
    finally { setBusy(false) }
  }

  async function sendMessage(event: React.FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (!selected || !newMessage.trim()) return
    setBusy(true); setError("")
    try {
      const response = await fetch(`/api/v1/disputes/${selected.id}/messages`, { method: "POST", credentials: "include", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ message: newMessage }) })
      if (!response.ok) throw new Error("Your message could not be sent. Please try again.")
      setNewMessage(""); await Promise.all([refreshMessages(selected.id), refreshItems()])
    } catch (cause) { setError(cause instanceof Error ? cause.message : "Your message could not be sent.") }
    finally { setBusy(false) }
  }

  async function resolveDispute() {
    if (!selected) return
    setBusy(true); setError("")
    try {
      const response = await fetch(`/api/v1/disputes/${selected.id}/resolve`, { method: "POST", credentials: "include" })
      if (!response.ok) throw new Error("Could not resolve this discussion.")
      await refreshItems()
    } catch (cause) { setError(cause instanceof Error ? cause.message : "Could not resolve this discussion.") }
    finally { setBusy(false) }
  }

  return <div className="grid min-h-[min(72vh,760px)] gap-4 lg:grid-cols-[minmax(17rem,0.36fr)_minmax(0,1fr)]">
    <Card className="flex min-h-[420px] min-w-0 flex-col overflow-hidden rounded-3xl">
      <CardHeader className="flex flex-row items-center justify-between gap-2 border-b px-4 py-3">
        <CardTitle className="text-base">Project threads</CardTitle>
        {canStartDiscussion && <Button type="button" size="sm" onClick={() => { setError(""); setOpening(value => !value) }} disabled={!projects.some(project => isAdmin || project.can_start_discussion) || demoMode}><Plus /> New</Button>}
      </CardHeader>
      {opening && <form onSubmit={createDispute} className="space-y-3 border-b p-4">
        <label className="grid gap-1.5 text-sm font-medium">User
          <select className="h-9 rounded-lg border border-input bg-background px-3 text-sm" value={ownerUsername} onChange={event => { const owner = event.target.value; const nextProgram = (projects.find(project => project.owner_username === owner && (isAdmin || project.can_start_discussion))?.program_name ?? ""); const nextProject = projects.find(project => project.owner_username === owner && (isAdmin || project.can_start_discussion) && (project.program_name ?? "") === nextProgram); setOwnerUsername(owner); setProgramName(nextProgram); setProjectId(String(nextProject?.id ?? "")) }} required>
            {[...new Set(projects.filter(project => isAdmin || project.can_start_discussion).map(project => project.owner_username))].map(owner => <option key={owner} value={owner}>@{owner}</option>)}
          </select>
        </label>
        <label className="grid gap-1.5 text-sm font-medium">YSWS program
          <select className="h-9 rounded-lg border border-input bg-background px-3 text-sm" value={programName} onChange={event => { const nextProgram = event.target.value; const nextProject = projects.find(project => project.owner_username === ownerUsername && (isAdmin || project.can_start_discussion) && (project.program_name ?? "") === nextProgram); setProgramName(nextProgram); setProjectId(String(nextProject?.id ?? "")) }} required>
            {[...new Set(projects.filter(project => project.owner_username === ownerUsername && (isAdmin || project.can_start_discussion)).map(project => project.program_name ?? ""))].map(program => <option key={program || "none"} value={program}>{program || "No YSWS program"}</option>)}
          </select>
        </label>
        <label className="grid gap-1.5 text-sm font-medium">Project
          <select className="h-9 rounded-lg border border-input bg-background px-3 text-sm" value={projectId} onChange={event => setProjectId(event.target.value)} required>
            {projects.filter(project => project.owner_username === ownerUsername && (isAdmin || project.can_start_discussion) && (project.program_name ?? "") === programName).map(project => <option key={project.id} value={project.id}>{project.name}</option>)}
          </select>
        </label>
        <Input value={subject} onChange={event => setSubject(event.target.value)} placeholder="What needs clarification?" maxLength={160} required aria-label="Discussion subject" />
        <Textarea value={draft} onChange={event => setDraft(event.target.value)} placeholder="Share the question or context…" maxLength={5000} rows={3} required aria-label="First message" />
        <div className="flex justify-end gap-2"><Button type="button" variant="ghost" onClick={() => setOpening(false)}>Cancel</Button><Button type="submit" disabled={busy}>{busy ? "Sending…" : "Start discussion"}</Button></div>
      </form>}
      <div className="min-h-0 flex-1 overflow-y-auto">
        {items.map(item => <button key={item.id} type="button" disabled={busy} onClick={() => { if (selectedId !== item.id) { setNewMessage(""); setError(""); setSelectedId(item.id) } }} aria-pressed={selectedId === item.id} className={`mx-2 my-1 block w-[calc(100%-1rem)] rounded-2xl p-4 text-left motion-safe:transition-colors hover:bg-muted/60 focus-visible:outline-2 focus-visible:outline-ring ${selectedId === item.id ? "bg-primary/10 ring-1 ring-inset ring-primary/30" : ""}`}>
          <div className="flex items-start justify-between gap-2"><span className="min-w-0 truncate font-semibold">{item.project_name}</span><Badge variant={item.status === "resolved" ? "secondary" : "outline"}>{statusLabel(item.status, item.is_owner)}</Badge></div>
          <span className="mt-1 block truncate text-sm">{item.subject}</span>
          <span className="mt-1 block truncate text-xs text-muted-foreground">{item.latest_message ?? "No messages yet"}</span>
          <span className="mt-2 block text-xs text-muted-foreground">{item.program_name ? `${item.program_name} · ` : ""}<LocalizedDateTime value={item.updated_at} /></span>
        </button>)}
        {!items.length && !opening && <div className="p-5 text-sm text-muted-foreground">{projects.length ? "No project discussions yet. An assigned reviewer or admin can open one when something needs clarification." : "No project discussions yet."}</div>}
      </div>
    </Card>

    <Card className="flex min-h-[420px] min-w-0 flex-col overflow-hidden rounded-3xl">
      {selected ? <>
        <CardHeader className="flex flex-row items-start justify-between gap-3 border-b px-5 py-4">
          <div className="min-w-0"><p className="text-xs text-muted-foreground">{selected.project_name}{selected.program_name ? ` · ${selected.program_name}` : ""}</p><CardTitle className="mt-1 text-lg">{selected.subject}</CardTitle><p className="mt-1 text-xs text-muted-foreground">Project owner @{selected.owner_username}</p></div>
          <div className="flex shrink-0 items-center gap-2"><Badge variant={selected.status === "resolved" ? "secondary" : "outline"}>{statusLabel(selected.status, selected.is_owner)}</Badge>{!demoMode && !selected.is_owner && selected.status !== "resolved" && <Button type="button" size="sm" variant="outline" onClick={() => void resolveDispute()} disabled={busy}><Check /> Resolve</Button>}</div>
        </CardHeader>
        <div className="flex-1 space-y-4 overflow-y-auto bg-muted/15 p-4 sm:p-6" aria-live="polite" aria-label="Discussion messages">
          {messages.map(message => <div key={message.id} className={`flex ${message.mine ? "justify-end" : "justify-start"}`}>
            <div className={`max-w-[min(88%,42rem)] rounded-2xl border px-4 py-3 ${message.mine ? "rounded-br-md bg-primary/10" : "rounded-bl-md bg-card"}`}>
              <div className="mb-1 flex items-center gap-2 text-xs text-muted-foreground"><b className="text-foreground">{message.mine ? "You" : `@${message.author_username}`}</b><span><LocalizedDateTime value={message.created_at} /></span></div>
              <p className="m-0 whitespace-pre-wrap break-words text-sm leading-relaxed">{message.body}</p>
            </div>
          </div>)}
          {activeThread?.id !== selectedId && <div role="status" aria-label="Loading conversation" className="grid gap-4 motion-reduce:[&>*]:animate-none">
            <Skeleton className="h-16 w-2/3 rounded-3xl" />
            <Skeleton className="ml-auto h-12 w-1/2 rounded-3xl" />
          </div>}
          {activeThread?.id === selectedId && !messages.length && <div className="flex h-full min-h-40 flex-col items-center justify-center text-center text-sm text-muted-foreground"><MessageSquareText className="mb-2 size-6" /><p>{activeThread.failed ? "Couldn’t load this conversation. Retrying shortly." : "No messages yet."}</p></div>}
        </div>
        {demoMode ? <p className="m-0 border-t px-4 py-3 text-xs text-muted-foreground">Example conversation · sample data only. Replies are disabled in demo mode.</p> : <form onSubmit={sendMessage} className="flex items-end gap-2 border-t p-3 sm:p-4">
          <Textarea value={newMessage} onChange={event => setNewMessage(event.target.value)} placeholder="Reply to this project thread…" maxLength={5000} rows={2} className="min-h-12 resize-y" aria-label="Reply" required />
          <Button type="submit" size="icon" aria-label="Send reply" disabled={busy || !newMessage.trim()}><Send /></Button>
        </form>}
      </> : <CardContent className="flex flex-1 flex-col items-center justify-center p-8 text-center"><MessageSquareText className="mb-3 size-8 text-muted-foreground" /><h2 className="text-lg font-semibold">Project clarification</h2><p className="mt-2 max-w-sm text-sm text-muted-foreground">An assigned reviewer or admin can open a thread when project time or data needs clarification. Replies stay together with the project they’re about.</p>{canStartDiscussion && !demoMode && items.length === 0 && <Button className="mt-4" onClick={() => setOpening(true)} disabled={!projects.some(project => isAdmin || project.can_start_discussion)}><Plus /> Start a discussion</Button>}</CardContent>}
      {error && <p role="alert" className="border-t px-4 py-2 text-sm text-destructive">{error}</p>}
      {unavailable && <p className="border-t px-4 py-2 text-sm text-muted-foreground">Live dispute data is unavailable right now. The list will retry automatically.</p>}
    </Card>
  </div>
}
