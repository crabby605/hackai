import Link from "next/link"
import { CompatibilityChecker } from "./compatibility-checker"

const harnesses = [
  ["Claude Code", "Hooks", "Automatic local history"],
  ["Codex", "Hooks", "Automatic local history"],
  ["Cursor", "Prompt, tool, subagent, and session hooks", "No automatic history import"],
  ["GitHub Copilot CLI", "Prompt, transformed-prompt, tool, and session hooks", "Checkpoint reminders enter transformed model context; manual JSONL history import"],
  ["OpenCode", "Plugin hooks and MCP", "Automatic local database import"],
  ["Amp", "Workspace plugin for live prompt, tool-result, turn capture, and checkpoint context; HackAI MCP tools", "Opt into automatic backfill during `hackai track`, or run `hackai collect --backfill`; local parsing only"],
  ["Gemini CLI", "BeforeAgent checkpoint hook, MCP, and local history import", "Due opt-in annotation reminders are injected before a turn"],
  ["Antigravity", "Hooks", "No automatic history import"],
  ["Cline", "Workspace hooks on macOS/Linux; enable in settings", "Prompt, tool, and task capture with checkpoint context; no automatic history import"],
  ["Roo Code", "MCP annotation and stats tools", "No session capture or history import"],
  ["Zed", "No native adapter", "Manual JSONL import"],
  ["Windsurf", "Prompt and code-edit hooks", "No automatic history import"],
  ["Other tools", "Limited local event interfaces", "Aider wrapper; Qwen Code and Kimi Code transcript imports"],
  ["T3 Code", "T3 environment MCP adapter + supported underlying agents", "hackai track adds HackAI MCP to ~/.t3/userdata/settings.json. Lifecycle capture still depends on the selected underlying agent."],
  ["Remote / SSH", "Install HackAI, use `hackai login` or that host's `.hackai.cfg`, then track and sync normally", "The remote host collects and syncs to the same account; no local relay or port forward is needed"],
  ["ACP", "Stdio agent proxy", "ACP clients have no shared config format. Configure the ACP client's agent command to launch `hackai acp proxy --repo <project> -- <agent-command> [args...]`. Frames pass through unchanged; only derived features and event markers are stored."],
]

const capabilities = [
  ["Annotation checkpoints", "Harness-dependent", "Live prompt adapters share a project-local counter. Reminders enter model context in Claude Code, Codex, Gemini CLI, OpenCode, Antigravity, Cline, Amp, and Copilot CLI; Cursor and Windsurf show due reminders in hook output. The Aider wrapper and ACP proxy show them in terminal output. T3 and Roo expose the MCP tool; the agent must call it. Transcript-only imports cannot generate live checkpoints."],
  ["Backfill", "Partial", "Supported local histories can be imported; coverage depends on the harness."],
  ["WakaTime", "Compatible endpoint", "WakaTime plugins can authenticate with Basic base64(API key) or HackAI Bearer auth. HackAI does not automatically dual-forward an existing WakaTime setup."],
  ["Human vs. agent", "Available, estimated", "Human activity and estimated agent runtime are shown separately. Only human time can be credited."],
  ["YSWS review", "Admin tools", "Admins can review session evidence and time decisions through the review API."],
  ["Offline", "Available", "Sync snapshots queue locally and retry when the server is reachable and upload consent is enabled."],
  ["Self-host", "Available", "The API and web app can be run with PostgreSQL."],
  ["Public profile", "Available", "Profiles and stats cards follow profile and project sharing settings."],
  ["Windows, macOS, Linux", "Available", "CLI release builds and install flows target all three operating systems."],
  ["Install", "One-line", "Shell installer for macOS/Linux and PowerShell installer for Windows; manual steps are documented."],
]

export default function CompatibilityPage() {
  return <main className="mx-auto max-w-5xl px-5 py-12 sm:px-8">
    <Link href="/downloads" className="text-sm text-muted-foreground underline underline-offset-4">Back to downloads</Link>
    <p className="mt-8 text-xs font-semibold uppercase tracking-[0.18em] text-muted-foreground">Compatibility</p>
    <h1 className="mt-3 text-4xl font-medium tracking-tight">Works with your tools.</h1>
    <p className="mt-3 max-w-2xl text-sm leading-6 text-muted-foreground">Integration depth varies. Hooks capture live signals; history imports read supported local transcript formats. An import adapter does not mean the harness has native hooks.</p>

    <CompatibilityChecker />

    <section className="mt-10" aria-labelledby="harness-table-heading">
      <h2 id="harness-table-heading" className="text-xl font-medium">Harnesses and environments</h2>
      <div className="mt-4 overflow-x-auto rounded-lg border">
        <table className="w-full min-w-[680px] text-left text-sm">
          <thead className="bg-muted/40 text-xs text-muted-foreground"><tr><th className="px-4 py-3 font-medium">Tool</th><th className="px-4 py-3 font-medium">Live integration</th><th className="px-4 py-3 font-medium">History</th><th className="px-4 py-3 font-medium">What leaves your computer</th></tr></thead>
          <tbody>{harnesses.map(([tool, live, history]) => <tr key={tool} className="border-t"><th scope="row" className="px-4 py-3 font-medium">{tool}</th><td className="px-4 py-3 text-muted-foreground">{live}</td><td className="px-4 py-3 text-muted-foreground">{history}</td><td className="px-4 py-3 text-muted-foreground">Derived activity, scores, tokens, and supported session metadata. Raw prompts, replies, code, file paths, and tool output stay local. Feedback and session titles sync only when enabled.</td></tr>)}</tbody>
        </table>
      </div>
    </section>

    <section className="mt-10" aria-labelledby="capability-table-heading">
      <h2 id="capability-table-heading" className="text-xl font-medium">Product capabilities</h2>
      <div className="mt-4 overflow-x-auto rounded-lg border">
        <table className="w-full min-w-[640px] text-left text-sm">
          <thead className="bg-muted/40 text-xs text-muted-foreground"><tr><th className="px-4 py-3 font-medium">Capability</th><th className="px-4 py-3 font-medium">Coverage</th><th className="px-4 py-3 font-medium">Details</th></tr></thead>
          <tbody>{capabilities.map(([name, coverage, details]) => <tr key={name} className="border-t"><th scope="row" className="px-4 py-3 font-medium">{name}</th><td className="px-4 py-3">{coverage}</td><td className="px-4 py-3 text-muted-foreground">{details}</td></tr>)}</tbody>
        </table>
      </div>
    </section>

    <section className="mt-10 rounded-lg border bg-card p-5" aria-labelledby="privacy-heading">
      <h2 id="privacy-heading" className="text-lg font-medium">What leaves your computer</h2>
      <p className="mt-2 text-sm leading-6 text-muted-foreground">With dashboard sync enabled, HackAI sends derived activity, scores, and supported session metadata. Raw prompts, replies, code, file paths, and tool output stay local. Feedback and supported session titles sync only when collaboration feedback is enabled. Local-only mode keeps tracking data on the device.</p>
    </section>
    <p className="mt-8 text-sm text-muted-foreground">See the <Link className="underline underline-offset-4" href="https://github.com/crabby605/hackai/blob/main/docs/CLI.md">CLI guide</Link> for setup and the <Link className="underline underline-offset-4" href="/downloads#setup">install options</Link>.</p>
  </main>
}
