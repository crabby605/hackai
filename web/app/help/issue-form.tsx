"use client"

import { type FormEvent } from "react"
import { ArrowUpRight } from "lucide-react"
import { Button } from "@/components/ui/button"
import { Input } from "@/components/ui/input"

export function IssueForm({ issueUrl }: { issueUrl: string }) {
  function openIssue(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    const fields = new FormData(event.currentTarget)
    const issue = new URL(issueUrl)
    issue.searchParams.set("title", String(fields.get("title")).trim())
    issue.searchParams.set("body", [
      "### What happened", String(fields.get("actual")).trim(),
      "### What you expected", String(fields.get("expected")).trim(),
      "### Steps to reproduce", String(fields.get("steps")).trim(),
      "### Environment", String(fields.get("environment")).trim(),
    ].join("\n\n"))
    window.location.assign(issue.toString())
  }

  return (
    <form className="grid gap-4" onSubmit={openIssue}>
      <label className="grid gap-1.5 text-sm">Issue title
        <Input name="title" required maxLength={120} pattern=".*\S.*" />
      </label>
      <label className="grid gap-1.5 text-sm">What happened?
        <textarea className="min-h-20 rounded-md border bg-background p-2" name="actual" required maxLength={700} />
      </label>
      <label className="grid gap-1.5 text-sm">What did you expect?
        <textarea className="min-h-16 rounded-md border bg-background p-2" name="expected" required maxLength={350} />
      </label>
      <label className="grid gap-1.5 text-sm">Steps to reproduce
        <textarea className="min-h-20 rounded-md border bg-background p-2" name="steps" required maxLength={900} />
      </label>
      <label className="grid gap-1.5 text-sm">Operating system, HackAI version, and coding agent
        <Input name="environment" placeholder="macOS, 0.4.5, Claude Code" maxLength={180} />
      </label>
      <p className="text-sm text-muted-foreground">GitHub issues are public. Remove API keys, private paths, and raw conversations. You can review the draft before posting it on GitHub.</p>
      <Button className="w-fit" type="submit">Continue to GitHub <ArrowUpRight aria-hidden="true" /></Button>
    </form>
  )
}
