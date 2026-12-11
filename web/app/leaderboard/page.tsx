import { SearchableRows } from "@/components/searchable-rows"
import { TableCell } from "@/components/ui/table"
import { getJson } from "@/app/lib/api"
import { Card, CardContent } from "@/components/ui/card"

interface LeaderboardEntry {
  rank: number
  username: string
  display_name: string | null
  country_code: string | null
  human_seconds: number
  projects: number
}
interface Leaderboard { total_users: number; entries: LeaderboardEntry[] }

function formatDuration(seconds: number) {
  const hours = Math.floor(seconds / 3600)
  const minutes = Math.floor((seconds % 3600) / 60)
  return hours > 0 ? `${hours}h ${minutes}m` : `${minutes}m`
}
function flag(country: string | null) { return country && /^[A-Z]{2}$/.test(country) ? String.fromCodePoint(...[...country].map((letter) => 127397 + letter.charCodeAt(0))) : "" }

export default async function LeaderboardPage() {
  const data = await getJson<LeaderboardEntry[] | Leaderboard>("/api/v1/leaderboard")
  const entries: LeaderboardEntry[] = Array.isArray(data) ? data : (data?.entries ?? [])
  const totalUsers = Array.isArray(data) ? data.length : (data?.total_users ?? entries.length)
  return (
    <section className="data-page leaderboard-page">
      <div className="page-heading"><div><p className="eyebrow">Leaderboard</p><h1>Builders</h1><p className="heading-copy">Top 100 by recorded human time · {totalUsers} participating {totalUsers === 1 ? "builder" : "builders"}.</p></div></div>
      {!data ? <Card><CardContent><h2 className="font-semibold">The leaderboard is unavailable.</h2><p className="text-muted-foreground">Please try again shortly.</p></CardContent></Card> : entries.length === 0 ? <Card><CardContent><p className="text-muted-foreground">No public activity yet. Be the first builder to share a profile.</p></CardContent></Card> : <SearchableRows label="Search builders" headers={["Rank", "Builder", "Projects", "Human time"]} rows={entries.map(entry => ({
        id: entry.username,
        search: [entry.display_name, entry.username, entry.country_code].join(" "),
        content: <>
          <TableCell className="tabular-nums">{entry.rank}</TableCell>
          <TableCell><a className="font-medium underline-offset-4 hover:underline" href={`/profile/${encodeURIComponent(entry.username)}`}>{entry.display_name ?? entry.username} {flag(entry.country_code)}</a><br /><small className="text-muted-foreground">@{entry.username}</small></TableCell>
          <TableCell>{entry.projects}</TableCell>
          <TableCell className="tabular-nums">{formatDuration(entry.human_seconds)}</TableCell>
        </>,
      }))} />}
    </section>
  )
}
