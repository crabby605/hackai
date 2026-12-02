"use client"

import { useState } from "react"
import { useRouter } from "next/navigation"
import { Button } from "@/components/ui/button"

export function HardwareBan({ hash, banned }: { hash: string; banned: boolean }) {
  const router = useRouter()
  const [pending, setPending] = useState(false)
  const [error, setError] = useState("")
  async function changeBan() {
    if (!window.confirm(banned ? "Remove this hardware review flag?" : "Flag syncs from this fingerprint for admin review? Syncs will continue.")) return
    setPending(true)
    setError("")
    try {
      const response = await fetch("/api/v1/admin/hardware-ban", {
        method: banned ? "DELETE" : "POST",
        credentials: "include",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ sha256_hash: hash }),
      })
      if (!response.ok) throw new Error(`Hardware review flag update failed (HTTP ${response.status}).`)
      router.refresh()
    } catch (error) {
      setError(error instanceof Error ? error.message : "Hardware review flag update failed.")
    } finally {
      setPending(false)
    }
  }
  return <div>
    <Button variant={banned ? "outline" : "destructive"} size="sm" disabled={pending} onClick={changeBan}>
      {pending ? "Updating…" : banned ? "Remove review flag" : "Flag for review"}
    </Button>
    {error && <p role="alert">{error}</p>}
  </div>
}
