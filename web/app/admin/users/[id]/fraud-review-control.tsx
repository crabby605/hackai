"use client"

import { ReviewTime } from "./review-time"

import { useState } from "react"
import { Button } from "@/components/ui/button"

const choices = [
  ["confirmed_fraud", "Confirm fraud"],
  ["not_fraud", "Mark not fraud"],
  ["insufficient_evidence", "Insufficient evidence"],
] as const

export function FraudReviewControl({ userId, initialDecision, initialAdminId, initialDecidedAt }: { userId: string; initialDecision: string | null; initialAdminId: number | null; initialDecidedAt: string | null }) {
  const [decision, setDecision] = useState(initialDecision)
  const [adminId, setAdminId] = useState(initialAdminId)
  const [decidedAt, setDecidedAt] = useState(initialDecidedAt)
  const [pending, setPending] = useState(false)
  const [error, setError] = useState("")

  async function record(next: string) {
    setPending(true)
    setError("")
    try {
      const response = await fetch(`/api/v1/admin/users/${encodeURIComponent(userId)}/fraud-review`, {
        method: "POST",
        credentials: "include",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ decision: next }),
      })
      if (!response.ok) throw new Error("Decision could not be saved")
      const result = await response.json() as { decision: string; admin_user_id: number; decided_at: string }
      setDecision(result.decision)
      setAdminId(result.admin_user_id)
      setDecidedAt(result.decided_at)
    } catch {
      setError("Could not save the admin decision. Try again.")
    } finally {
      setPending(false)
    }
  }

  return <div className="mt-3 space-y-2">
    <p className="text-sm">Admin decision: <strong>{decision?.replaceAll("_", " ") ?? "not reviewed"}</strong>{adminId != null && decidedAt && <span className="text-muted-foreground"> · admin #{adminId} · <ReviewTime value={decidedAt} /></span>}</p>
    <div className="flex flex-wrap gap-2">{choices.map(([value, label]) => <Button key={value} size="sm" variant={decision === value ? "default" : "outline"} disabled={pending} onClick={() => void record(value)}>{label}</Button>)}</div>
    {error && <p role="alert" className="text-sm text-destructive">{error}</p>}
  </div>
}
