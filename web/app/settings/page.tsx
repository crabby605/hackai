import { redirect } from "next/navigation"
import { getJson } from "@/app/lib/api"
import ProfileBuilder from "./profile-builder"
import ApiKeyCard from "./api-key-card"
import DeviceSessions from "./device-sessions"
import { Button } from "@/components/ui/button"
import { SlackStatusSettings } from "./slack-status"

interface Me { username: string; display_name: string | null; avatar_url: string | null; profile_public: boolean; leaderboard_opt_out: boolean; country_code: string | null }

export default async function SettingsPage() {
  const me = await getJson<Me>("/api/v1/me")
  if (!me) redirect("/login")

  return <><ProfileBuilder initialProfile={me} /><SlackStatusSettings /><section className="settings-page settings-api-key"><ApiKeyCard /><DeviceSessions /></section><section className="settings-page settings-api-key"><div className="section-heading"><div><h2>Your data</h2><p>Download a readable HTML report and the JSON data behind your HackAI dashboard.</p></div></div><Button nativeButton={false} render={<a href="/api/v1/me/data-export.tar" download />}>Download data archive</Button></section></>
}
