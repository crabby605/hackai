"use client"

import { useState, type FormEvent } from "react"
import { Button } from "@/components/ui/button"
import { Input } from "@/components/ui/input"

export function ChooseUsername() {
  const [busy, setBusy] = useState(false)
  const [message, setMessage] = useState("")

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    const username = new FormData(event.currentTarget).get("username")
    setBusy(true)
    setMessage("")
    try {
      const response = await fetch("/api/v1/me/username", {
        method: "POST",
        credentials: "include",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ username }),
      })
      if (response.ok) {
        window.location.assign(new URL("/downloads?setup=1", window.location.origin).toString())
        return
      }
      setMessage(response.status === 409 ? "That username is taken. Try another." :
        response.status === 400 ? "Use 3–30 letters, numbers, or single hyphens between words." :
        "Couldn’t save your username. Try again.")
    } catch {
      setMessage("Couldn’t reach HackAI. Try again.")
    } finally {
      setBusy(false)
    }
  }

  return <form onSubmit={submit} className="space-y-3">
    <label className="grid gap-1 text-sm font-medium">
      Username
      <Input name="username" autoComplete="username" required minLength={3} maxLength={30} />
    </label>
    {message && <p role="alert" className="text-sm text-destructive">{message}</p>}
    <Button type="submit" disabled={busy}>{busy ? "Saving…" : "Continue"}</Button>
  </form>
}
