import { getJson } from "@/app/lib/api"
import { notFound } from "next/navigation"
import Image from "next/image"
import { StatsCardReferral } from "../stats-card-referral"
import { GithubReadmeButton } from "./github-readme-button"

export default async function StatsPage({ params, searchParams }: {
  params: Promise<{ username: string }>
  searchParams: Promise<{ utm_source?: string; utm_campaign?: string; project?: string }>
}) {
  const { username } = await params
  const encoded = encodeURIComponent(username)
  const { utm_source: source, utm_campaign: campaign, project } = await searchParams
  if (project !== undefined && (typeof project !== "string" || !/^[1-9][0-9]{0,18}$/.test(project))) notFound()
  const scope = project ? `?project=${project}` : ""
  const stats = await getJson<{ username: string; primary_harness: string | null }>(`/api/v1/users/${encoded}/stats${scope}`)
  if (!stats) notFound()

  return <section className="state-card space-y-4">
    {campaign === "hackai_stats_card" && typeof source === "string" && source.length > 0 && source.length <= 64 &&
      <StatsCardReferral source={source} />}
    <h1 className="text-2xl font-semibold">HackAI stats</h1>
    <Image unoptimized src={`/profile/${encoded}/stats.png${scope}`} alt={`HackAI stats for @${stats.username}${stats.primary_harness ? ` using ${stats.primary_harness}` : ""}`} width={500} height={185} className="h-auto max-w-full" />
    <GithubReadmeButton username={stats.username} projectId={project} />
  </section>
}
