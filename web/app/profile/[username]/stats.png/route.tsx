import { getJson } from "@/app/lib/api"
import { ImageResponse } from "next/og"

type Stats = { username: string; credited_seconds: number; sessions: number; primary_harness: string | null }

function harnessIcon(harness: string | null): string | null {
  if (!harness) return null
  const value = harness.toLowerCase().replace(/[^a-z0-9]+/g, "-")
  const brands: Record<string, string> = {
    "claude-code": "anthropic", claude: "anthropic", codex: "openai", "gemini-cli": "googlegemini",
    cursor: "cursor", opencode: "opencode", windsurf: "codeium", aider: "aider", cline: "cline",
  }
  return brands[value] ?? null
}

export async function GET(request: Request, { params }: { params: Promise<{ username: string }> }) {
  const { username } = await params
  const project = new URL(request.url).searchParams.get("project")
  if (project !== null && !/^[1-9][0-9]{0,18}$/.test(project)) {
    return new Response(null, { status: 400 })
  }
  const scope = project === null ? "" : `?project=${project}`
  const stats = await getJson<Stats>(`/api/v1/users/${encodeURIComponent(username)}/stats${scope}`)
  if (!stats) return new Response(null, { status: 404, headers: { "Cache-Control": "no-store" } })

  const minutes = Math.floor(stats.credited_seconds / 60)
  const brand = harnessIcon(stats.primary_harness)
  const iconUrl = brand ? `https://cdn.simpleicons.org/${brand}/ffffff` : null
  return new ImageResponse(
    <div style={{ display: "flex", width: "100%", height: "100%", flexDirection: "column", justifyContent: "center", gap: 12, padding: 28, color: "#fafafa", background: "#18181b", border: "1px solid #3f3f46", borderRadius: 16 }}>
      <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center" }}>
        <span style={{ color: "#c4b5fd", fontSize: 22, fontWeight: 700 }}>HackAI</span>
        <span style={{ color: "#a1a1aa", fontSize: 18 }}>@{stats.username}</span>
      </div>
      {stats.sessions === 0 ? <span style={{ fontSize: 24 }}>No public sessions yet</span> : <div style={{ display: "flex", gap: 22, fontSize: 24 }}>
        <span>{Math.floor(minutes / 60)}h {minutes % 60}m credited</span>
        <span>{stats.sessions.toLocaleString()} sessions</span>
      </div>}
      <span style={{ color: "#a1a1aa", fontSize: 15 }}>{project ? "Project activity" : "Public project activity"}</span>
      {stats.primary_harness && <div style={{ display: "flex", alignItems: "center", gap: 8, color: "#d4d4d8", fontSize: 14 }}>
        {iconUrl && <img src={iconUrl} width={18} height={18} alt="" />}
        <span>Most used harness: {stats.primary_harness}</span>
      </div>}
    </div>,
    { width: 500, height: 185, headers: { "Cache-Control": "no-store" } },
  )
}
