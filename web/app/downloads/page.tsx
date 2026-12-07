import { getJson } from "@/app/lib/api"
import { DownloadSetup, type ReleaseInfo } from "./download-setup"
import Link from "next/link"
import { redirect } from "next/navigation"

const repo = "https://github.com/crabby605/hackai"
const latest = `${repo}/releases/latest`
const raw = "https://raw.githubusercontent.com/crabby605/hackai/main"

async function latestRelease(): Promise<ReleaseInfo> {
  const fallback: ReleaseInfo = {
    version: null,
    releaseUrl: latest,
    unixInstaller: `${raw}/scripts/install-cli.sh`,
    windowsInstaller: `${raw}/install.ps1`,
    assets: [],
  }
  try {
    const response = await fetch("https://api.github.com/repos/crabby605/hackai/releases/latest", {
      headers: { Accept: "application/vnd.github+json" },
      next: { revalidate: 300 },
      signal: AbortSignal.timeout(4000),
    })
    if (!response.ok) return fallback
    const release = await response.json() as { tag_name?: string; assets?: { name: string }[] }
    if (!release.tag_name || !/^v?\d+\.\d+\.\d+(?:[-.][\w.-]+)?$/.test(release.tag_name)) return fallback
    const assets = release.assets?.map(asset => asset.name) ?? []
    const tag = encodeURIComponent(release.tag_name)
    const base = `${repo}/releases/download/${tag}`
    return {
      version: release.tag_name,
      releaseUrl: `${repo}/releases/tag/${tag}`,
      unixInstaller: assets.includes("install-cli.sh") ? `${base}/install-cli.sh` : fallback.unixInstaller,
      windowsInstaller: assets.includes("install.ps1") ? `${base}/install.ps1` : fallback.windowsInstaller,
      assets,
    }
  } catch {
    return fallback
  }
}

export default async function DownloadsPage({ searchParams }: {
  searchParams: Promise<{ setup?: string }>
}) {
  const { setup } = await searchParams
  const [release, user] = await Promise.all([
    latestRelease(),
    getJson<{ username: string; needs_username: boolean }>("/api/v1/me"),
  ])

  if (user?.needs_username) redirect("/onboarding")
  const firstSync = setup === "1" && !!user
  const snapshot = firstSync ? await getJson<{ last_sync_at?: string | null }>("/api/v1/dashboard/snapshot") : null

  return <main className="downloads-page">
    <header className="marketing-nav">
      <Link className="marketing-brand" href="/">Hack<span>AI</span></Link>
      <nav aria-label="Marketing navigation">
        <Link href="/">Home</Link>
        <Link href="/downloads" aria-current="page">Downloads</Link>
        <Link href="/compatibility">Compatibility</Link>
        <Link href={user ? "/dashboard" : "/login?and=%2Fdownloads"} className="marketing-signin">{user ? "Dashboard" : "Sign in"}</Link>
      </nav>
    </header>
    <section className="downloads-hero">
      <h1>Set up HackAI</h1>
    </section>
    <DownloadSetup release={release} signedIn={Boolean(user)} firstSync={firstSync} initiallySynced={Boolean(snapshot?.last_sync_at)} />
  </main>
}
