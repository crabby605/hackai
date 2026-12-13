"use client"

import { useMemo, useState } from "react"

type Requirement = {
  name: string
  status: "yes" | "partial" | "no"
  detail: string
}

const requirements: Requirement[] = [
  { name: "Claude Code", status: "yes", detail: "Hooks and local transcript history." },
  { name: "Codex", status: "yes", detail: "Hooks and local rollout history." },
  { name: "Cursor", status: "yes", detail: "Prompt, tool, subagent, and session hooks." },
  { name: "Copilot CLI", status: "yes", detail: "Project hooks; history can be imported." },
  { name: "OpenCode", status: "yes", detail: "Plugin hooks, MCP, and local history." },
  { name: "Amp", status: "partial", detail: "hackai track installs a workspace plugin for live prompt, tool-result, and turn signals, supported checkpoint-context injection, plus HackAI MCP. Opt into previous-session parsing during track to import matching threads through the signed-in Amp CLI; run hackai collect --backfill later. Parsing stays local." },
  { name: "Gemini CLI", status: "yes", detail: "BeforeAgent hook injects due annotation checkpoints; MCP tools and local history import are also available." },
  { name: "Antigravity", status: "yes", detail: "Native prompt and tool hooks." },
  { name: "Cline / Roo", status: "partial", detail: "Cline workspace hooks are installed on macOS/Linux; Roo MCP tools only." },
  { name: "Zed", status: "partial", detail: "Supported JSONL history import; no native collector." },
  { name: "Windsurf", status: "yes", detail: "Prompt and code-edit hooks." },
  { name: "Other tools", status: "partial", detail: "Aider wrapper; Qwen Code and Kimi Code transcript import." },
  { name: "T3 Code", status: "partial", detail: "hackai track configures HackAI MCP in T3's environment settings. Lifecycle capture depends on the underlying agent adapter." },
  { name: "Remote / SSH", status: "yes", detail: "Install HackAI remotely, sign in with `hackai login` or that host's `.hackai.cfg`, then track and sync normally to the same account." },
  { name: "ACP", status: "partial", detail: "Stdio proxy for compatible agents. Each ACP client needs its own launch-command setting because ACP has no shared client config format." },
  { name: "Backfill", status: "partial", detail: "Available for supported local history formats." },
  { name: "WakaTime", status: "partial", detail: "Heartbeat ingest accepts WakaTime Basic API-key auth; no automatic dual-forwarding." },
  { name: "You vs. agent", status: "partial", detail: "Human activity and estimated agent runtime are separate; only human time is creditable." },
  { name: "YSWS review", status: "yes", detail: "Admin review and evidence APIs are available." },
  { name: "Offline", status: "yes", detail: "Local queue retries when the server returns." },
  { name: "Self-host", status: "yes", detail: "Self-host the API and web app with PostgreSQL." },
  { name: "Public profile", status: "yes", detail: "Public profiles and stats cards follow sharing settings." },
  { name: "Windows, Mac, Linux", status: "yes", detail: "CLI release and install flows target all three." },
  { name: "One-line install", status: "yes", detail: "Shell install for macOS/Linux and PowerShell for Windows." },
  { name: "Privacy", status: "yes", detail: "Derived activity syncs; prompt text, code, paths, and tool output stay local." },
]

const initial = new Set([
  "Claude Code", "Codex", "Cursor", "Copilot CLI", "OpenCode", "Gemini CLI",
  "Backfill", "You vs. agent", "YSWS review", "Offline", "Public profile",
  "Windows, Mac, Linux", "One-line install", "Privacy",
])

export function CompatibilityChecker() {
  const [selected, setSelected] = useState(initial)
  const chosen = useMemo(() => requirements.filter((item) => selected.has(item.name)), [selected])
  const score = chosen.length === 0 ? null : Math.round(chosen.reduce((sum, item) => sum + (item.status === "yes" ? 1 : item.status === "partial" ? 0.5 : 0), 0) / chosen.length * 100)
  const limits = requirements.filter((item) => item.status !== "yes")

  function toggle(name: string) {
    setSelected((previous) => {
      const next = new Set(previous)
      if (next.has(name)) next.delete(name)
      else next.add(name)
      return next
    })
  }

  return <>
    <section className="mt-8" aria-labelledby="requirements-heading">
      <div className="flex flex-wrap items-end justify-between gap-3">
        <div>
          <p className="text-xs uppercase tracking-widest text-muted-foreground">Choose what matters</p>
          <h2 id="requirements-heading" className="mt-1 text-xl font-medium">Your setup</h2>
        </div>
        <button type="button" onClick={() => setSelected(new Set(requirements.map((item) => item.name)))} className="text-sm text-muted-foreground underline underline-offset-4">Select all</button>
      </div>
      <div className="mt-4 flex flex-wrap gap-2">
        {requirements.map((item) => {
          const active = selected.has(item.name)
          return <button key={item.name} type="button" aria-pressed={active} onClick={() => toggle(item.name)} className={`rounded-full border px-3 py-1.5 text-xs transition-colors ${active ? "border-orange-500 bg-orange-500/10 text-foreground" : "text-muted-foreground hover:bg-muted/50"}`}>
            <span aria-hidden="true" className="mr-1.5">{active ? "✓" : "+"}</span>{item.name}
          </button>
        })}
      </div>
    </section>

    <section className="mt-6 rounded-xl border bg-card p-5 sm:p-6" aria-live="polite" aria-labelledby="fit-heading">
      <div className="flex flex-wrap items-start justify-between gap-4">
        <div>
          <p className="text-xs uppercase tracking-widest text-muted-foreground">Best for your setup</p>
          <h2 id="fit-heading" className="mt-1 text-2xl font-medium">HackAI</h2>
          <p className="mt-2 max-w-2xl text-sm text-muted-foreground">Fit is based on the requirements you selected. Partial integrations count as half; unsupported integrations count as zero.</p>
        </div>
        <div className="text-right"><span className="text-4xl font-medium">{score === null ? "—" : `${score}%`}</span><p className="text-xs text-muted-foreground">{chosen.length} requirements</p></div>
      </div>
      {chosen.length === 0 ? <p className="mt-5 text-sm text-muted-foreground">Select one or more requirements to see how HackAI fits.</p> : <div className="mt-5 grid gap-4 sm:grid-cols-2">
        <div className="rounded-lg border p-4"><h3 className="font-medium">Works well</h3><p className="mt-1 text-sm text-muted-foreground">{chosen.filter((item) => item.status === "yes").length} selected requirements have full support.</p></div>
        <div className="rounded-lg border p-4"><h3 className="font-medium">Check these limits</h3><ul className="mt-2 space-y-2 text-sm text-muted-foreground">{limits.map((item) => <li key={item.name}><span className="font-medium text-foreground">{item.name} · {item.status === "partial" ? "Partial" : "Not supported"}.</span> {item.detail}</li>)}</ul></div>
      </div>}
      <p className="mt-4 text-xs text-muted-foreground">Coverage describes HackAI only. This page does not compare other trackers.</p>
    </section>
  </>
}
