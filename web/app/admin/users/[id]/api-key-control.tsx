"use client"

import { useState } from "react"
import { Button } from "@/components/ui/button"

export function AdminApiKeyControl({ userId, username }: { userId: string; username: string }) {
  const [busy, setBusy] = useState(false)
  const [key, setKey] = useState("")
  const [message, setMessage] = useState("")

  async function issueAndCopy() {
    if (!window.confirm(`Issue a new API key for @${username}? This immediately revokes their current key.`)) return
    setBusy(true)
    setKey("")
    setMessage("")
    try {
      const response = await fetch(`/api/v1/admin/users/${encodeURIComponent(userId)}/api-key`, {
        method: "POST",
        credentials: "include",
      })
      if (!response.ok) throw new Error("Could not issue an API key.")
      const body = await response.json() as { api_key?: string }
      if (!body.api_key) throw new Error("The server returned no API key.")
      setKey(body.api_key)
      try {
        await navigator.clipboard.writeText(body.api_key)
        setMessage("New key copied. The user’s previous key was revoked.")
      } catch {
        setMessage("New key issued. Copy it below and share it with the account owner securely.")
      }
    } catch (error) {
      setMessage(error instanceof Error ? error.message : "Could not issue an API key.")
    } finally {
      setBusy(false)
    }
  }

  async function copy() {
    if (!key) return
    try {
      await navigator.clipboard.writeText(key)
      setMessage("Copied. Share the key with the account owner securely.")
    } catch {
      setMessage("Clipboard access failed. Select and copy the key manually.")
    }
  }

  return <section className="my-6 rounded-xl border bg-card p-4">
    <div className="flex flex-wrap items-center justify-between gap-3">
      <div><h2 className="text-base font-semibold">CLI API key</h2><p className="mt-1 text-sm text-muted-foreground">Issue a replacement for account support. This revokes every active key and is recorded in the admin audit log.</p></div>
      <Button type="button" variant="outline" onClick={() => void issueAndCopy()} disabled={busy}>{busy ? "Issuing…" : "Generate and copy key"}</Button>
    </div>
    {key && <div className="mt-3 flex flex-wrap gap-2"><input aria-label="New API key" readOnly value={key} className="min-w-0 flex-1 rounded-md border bg-background px-3 py-2 font-mono text-xs" /><Button type="button" variant="outline" onClick={() => void copy()}>Copy again</Button></div>}
    {message && <p className="mt-2 text-sm" role="status">{message}</p>}
  </section>
}
