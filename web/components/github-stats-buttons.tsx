"use client"

import { useState } from "react"
import { Button, buttonVariants } from "@/components/ui/button"

export function GitHubStatsButtons({ username }: { username: string }) {
  const [status, setStatus] = useState("")
  const profilePath = `/profile/${encodeURIComponent(username)}`
  const imagePath = `${profilePath}/stats.png`

  async function copyMarkdown() {
    const image = new URL(imagePath, window.location.origin).href
    const destination = new URL(`${profilePath}/stats`, window.location.origin)
    destination.searchParams.set("utm_source", "github")
    destination.searchParams.set("utm_medium", "readme")
    destination.searchParams.set("utm_campaign", "hackai_stats_card")
    try {
      await navigator.clipboard.writeText(`[![HackAI coding stats](${image})](${destination.href})`)
      setStatus("Copied")
    } catch {
      setStatus("Clipboard unavailable")
    }
  }

  return <div className="flex flex-wrap items-center gap-2">
    <Button variant="outline" size="sm" onClick={copyMarkdown}>Copy GitHub Markdown</Button>
    <a href={imagePath} target="_blank" rel="noreferrer" className={buttonVariants({ variant: "outline", size: "sm" })}>Preview stats card</a>
    <span className="basis-full text-xs text-muted-foreground">Public profiles include projects by default. Change sharing per project in Edit project.</span>
    <span role="status" className="text-xs text-muted-foreground">{status}</span>
  </div>
}
