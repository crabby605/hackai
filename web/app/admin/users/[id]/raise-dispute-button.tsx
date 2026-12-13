"use client"

import { useRouter } from "next/navigation"
import { useState } from "react"
import { Button } from "@/components/ui/button"
import { Input } from "@/components/ui/input"
import { Textarea } from "@/components/ui/textarea"

export function RaiseDisputeButton({ projectId, projectName, programName }: { projectId: string; projectName: string; programName: string | null }) {
  const router = useRouter()
  const [open, setOpen] = useState(false)
  const [subject, setSubject] = useState("")
  const [message, setMessage] = useState("")
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState("")

  async function submit(event: React.FormEvent<HTMLFormElement>) {
    event.preventDefault()
    setBusy(true)
    setError("")
    try {
      const response = await fetch("/api/v1/disputes", {
        method: "POST",
        credentials: "include",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ project_id: Number(projectId), subject, message }),
      })
      if (!response.ok) {
        setError(response.status === 403
          ? "Your admin access could not be confirmed. Refresh and try again."
          : response.status === 404
            ? "This project is no longer available. Refresh the account review."
            : "Could not raise the dispute. Check the details and try again.")
        return
      }
      router.push("/disputes")
      router.refresh()
    } catch {
      setError("Could not reach the server. Your dispute was not submitted.")
    } finally {
      setBusy(false)
    }
  }

  return <div className="relative shrink-0">
    <Button type="button" size="sm" variant="outline" onClick={() => { setOpen(value => !value); setError("") }} aria-expanded={open}>
      {open ? "Cancel" : "Raise a dispute"}
    </Button>
    {open && <form onSubmit={submit} className="mt-3 grid w-full min-w-[min(22rem,70vw)] gap-3 rounded-2xl border bg-card p-4 sm:absolute sm:right-0 sm:z-10 sm:w-[min(28rem,80vw)]">
      <div>
        <p className="text-sm font-semibold">Ask about {projectName}</p>
        <p className="mt-1 text-xs text-muted-foreground">YSWS submission: {programName ?? "No program selected"}. This uses the project owner’s current selection.</p>
      </div>
      <Input value={subject} onChange={event => setSubject(event.target.value)} placeholder="What needs clarification?" maxLength={160} aria-label="Dispute subject" required />
      <Textarea value={message} onChange={event => setMessage(event.target.value)} placeholder="Explain the time or data discrepancy for the project owner…" maxLength={5000} rows={4} aria-label="Dispute details" required />
      {error && <p role="alert" className="m-0 text-sm text-destructive">{error}</p>}
      <div className="flex justify-end"><Button type="submit" disabled={busy}>{busy ? "Sending…" : "Send to project owner"}</Button></div>
    </form>}
  </div>
}
