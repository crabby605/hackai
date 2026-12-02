"use client"

import { useState } from "react"
import { Button, buttonVariants } from "@/components/ui/button"

export function GitHubStatsButtons({ username }: { username: string }) {
  const [status, setStatus] = useState("")
  const profilePath = `/profile/${encodeURIComponent(username)}`
  const imagePath = `${profilePath}/stats.png`

  async function copyMarkdown() {
    const profile = new URL(profilePath, window.location.origin).href
    const image = new URL(imagePath, window.location.origin).href
    try {
      await navigator.clipboard.writeText(`[![HackAI coding stats](${image})](${profile})`)
      setStatus("Copied")
    } catch {
      setStatus("Clipboard unavailable")
    }
  }

  return <div className="flex flex-wrap items-center gap-2">
    <Button variant="outline" size="sm" onClick={copyMarkdown}>Copy GitHub Markdown</Button>
    <a href={imagePath} target="_blank" rel="noreferrer" className={buttonVariants({ variant: "outline", size: "sm" })}>Preview stats card</a>
    <span role="status" className="text-xs text-muted-foreground">{status}</span>
  </div>
}
