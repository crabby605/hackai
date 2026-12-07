import { redirect } from "next/navigation"
import { getJsonResult } from "@/app/lib/api"
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card"
import { ChooseUsername } from "./choose-username"

export default async function OnboardingPage() {
  const viewer = await getJsonResult<{ needs_username: boolean }>("/api/v1/me")
  if (!viewer.ok) {
    if (viewer.status === 401) redirect("/login?and=%2Fonboarding")
    return <section className="state-card"><h1>Setup is temporarily unavailable</h1><a href="/onboarding">Try again</a></section>
  }
  if (!viewer.data.needs_username) redirect("/downloads?setup=1")
  return <section className="data-page">
    <Card className="max-w-lg">
      <CardHeader><CardTitle>Choose a HackAI username</CardTitle></CardHeader>
      <CardContent className="space-y-4">
        <p className="text-sm text-muted-foreground">Your Slack username is already in use on HackAI.</p>
        <ChooseUsername />
        <a className="text-sm underline" href="/profile/crabby605">Need help? Visit Vihaan’s profile</a>
      </CardContent>
    </Card>
  </section>
}
