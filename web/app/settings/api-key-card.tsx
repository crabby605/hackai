"use client"

import { useState } from "react"
import { Button } from "@/components/ui/button"
import { Card, CardContent, CardHeader } from "@/components/ui/card"

export default function ApiKeyCard() {
  const [key, setKey] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const [message, setMessage] = useState("")

  async function rotate(copyImmediately = false) {
    if (copyImmediately && !window.confirm("Create and copy a replacement API key? This revokes your current key.")) return
    setBusy(true)
    setMessage("")
    try {
      const response = await fetch("/api/v1/me/api-key", { method: "POST", credentials: "include" })
      if (!response.ok) throw new Error("Couldn’t rotate the API key.")
      const body = await response.json() as { api_key?: string }
      if (!body.api_key) throw new Error("The server returned no API key.")
      setKey(body.api_key)
      if (copyImmediately) {
        try {
          await navigator.clipboard.writeText(body.api_key)
          setMessage("New key copied. Keep it private; your previous key was revoked.")
        } catch {
          setMessage("New key created. Copy it below; your previous key was revoked.")
        }
      } else {
        setMessage("New key created. Copy it before leaving Settings; it cannot be recovered later.")
      }
    } catch (error) {
      setMessage(error instanceof Error ? error.message : "Couldn’t rotate the API key.")
    } finally {
      setBusy(false)
    }
  }

  async function copy() {
    if (!key) return
    try {
      await navigator.clipboard.writeText(key)
      setMessage("Copied. Keep it private.")
    } catch {
      setMessage("Clipboard access failed. Select and copy the key manually.")
    }
  }

  return (
    <Card className="settings-card">
      <CardHeader className="settings-card-heading"><div><h2>CLI API key</h2><p>Use this key with <code>hackai login --api-key</code> or <code>HACKAI_API_KEY</code>. Only one active key is kept. Creating a replacement immediately revokes your current key.</p></div></CardHeader>
      <CardContent>
        <div className="api-key-row">
          <code aria-label={key ? "New API key" : "API key, hidden"} style={{ overflowWrap: "anywhere", flex: "1 1 24rem" }}>{key ?? "••••••••••"}</code>
          {key && <Button type="button" variant="outline" onClick={copy}>Copy</Button>}
          <Button type="button" onClick={() => void rotate()} disabled={busy}>{busy ? "Rotating…" : "Rotate key"}</Button>
          <Button type="button" variant="outline" onClick={() => void rotate(true)} disabled={busy}>{busy ? "Creating…" : "Rotate & copy"}</Button>
        </div>
        <p className="field-help" role="status">{message || "The server stores only a hash. You can copy a key when it is issued, but it cannot be recovered later."}</p>
      </CardContent>
    </Card>
  )
}
