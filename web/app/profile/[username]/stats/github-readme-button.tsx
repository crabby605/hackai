"use client"

import { useState } from "react"
import { Button } from "@/components/ui/button"

export function GithubReadmeButton({ username, projectId }: { username: string; projectId?: string }) {
  const [copied, setCopied] = useState(false)
  const encoded = encodeURIComponent(username)
  function copyMarkdown() {
    const base = window.location.origin
    const project = projectId ? `&project=${encodeURIComponent(projectId)}` : ""
    const image = `${base}/profile/${encoded}/stats.png?utm_source=github&utm_campaign=hackai_stats_card${project}`
    const profile = `${base}/profile/${encoded}/stats?utm_source=github&utm_campaign=hackai_stats_card${project}`
    void navigator.clipboard.writeText(`[![HackAI stats for @${username}](${image})](${profile})`)
      .then(() => { setCopied(true); window.setTimeout(() => setCopied(false), 2000) })
  }

  return <div className="space-y-2">
    <Button type="button" variant="outline" onClick={copyMarkdown}>{copied ? "Copied README markdown" : "Add stats card to GitHub"}</Button>
    <p className="text-xs text-muted-foreground">The card shows credited time and your most used harness, with its icon.</p>
  </div>
}
