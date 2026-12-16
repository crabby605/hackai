import Link from "next/link"
import { GitHubStatsButtons } from "@/components/github-stats-buttons"

export function DashboardShareStats({ username, profilePublic }: { username: string; profilePublic: boolean }) {
  return <section className="md-card md-card-outlined md-share-card" aria-labelledby="share-heading">
    <header className="md-card-heading">
      <div>
        <h3 id="share-heading">Share your stats</h3>
        <p className="md-card-sub">Show your build activity on your profile and GitHub README.</p>
      </div>
    </header>
    <div className="md-actions">
      {profilePublic && <Link className="md-button md-button-tonal" href={`/profile/${encodeURIComponent(username)}`}>Public profile</Link>}
      <GitHubStatsButtons username={username} />
    </div>
  </section>
}
