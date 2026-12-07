"use client"

import { useState } from "react"
import Link from "next/link"
import { Button, buttonVariants } from "@/components/ui/button"

export function FirstSync({ initiallySynced }: { initiallySynced: boolean }) {
  const [synced, setSynced] = useState(initiallySynced)
  const [busy, setBusy] = useState(false)
  const [message, setMessage] = useState("")

  async function checkSync() {
    setBusy(true)
    try {
      const result = await fetch("/api/v1/dashboard/snapshot", { credentials: "include", cache: "no-store" })
      if (!result.ok) throw new Error("Sync status unavailable")
      const snapshot = await result.json() as { last_sync_at?: string | null }
      setSynced(Boolean(snapshot.last_sync_at))
      setMessage(snapshot.last_sync_at ? "First sync received." : "No sync yet. In your project folder, run hackai sync and check again.")
    } catch {
      setMessage("Couldn’t check sync status. Sign in again if your session expired.")
    } finally {
      setBusy(false)
    }
  }

  return <div className="space-y-2">
    {synced ? <Link href="/dashboard" className={buttonVariants()}>Open dashboard</Link> :
      <Button onClick={checkSync} disabled={busy}>{busy ? "Checking…" : "Check first sync"}</Button>}
    <p role="status" className="text-sm text-muted-foreground">{message || (synced ? "First sync received." : "")}</p>
    <a className="text-sm underline" href="/profile/crabby605">Need help? Visit Vihaan’s profile</a>
  </div>
}
