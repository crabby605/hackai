import { ArrowUpRight, ChevronDown, MessageCircle } from "lucide-react"
import { buttonVariants } from "@/components/ui/button"
import { Card, CardContent, CardHeader } from "@/components/ui/card"
import { IssueForm } from "./issue-form"

export const metadata = { title: "Get help · HackAI" }

const questions = [
  {
    title: "How do I start tracking?",
    answer: <>Install the CLI, open a terminal in your project folder, and run <code>hackai track</code>. Choose dashboard sync if you want to see your work online.</>,
  },
  {
    title: "Why is a session missing?",
    answer: <>Run <code>hackai status</code> from the project folder to check tracking and sync settings. Confirm your agent is on the <a className="underline" href="/compatibility">compatibility list</a>, then run <code>hackai sync</code>.</>,
  },
  {
    title: "Why is some time awaiting review?",
    answer: <>Imported activity from before you started tracking can require a review. The dashboard shows that time in amber until it’s approved. Estimated agent runtime stays separate from credited human time.</>,
  },
  {
    title: "What leaves my computer?",
    answer: <>With dashboard sync enabled, HackAI uploads derived activity and scores. Raw prompts and tool output stay local. Choose local-only tracking to keep activity on your device.</>,
  },
]

export default function HelpPage() {
  return <section aria-labelledby="help-title" className="help-page mx-auto grid w-full min-w-0 max-w-3xl gap-5">
    <h1 id="help-title" className="text-3xl font-medium">Get help</h1>
    <Card size="sm" className="min-w-0 gap-2">
      <CardHeader><h2 className="text-xl font-medium">Frequently asked questions</h2></CardHeader>
      <CardContent className="min-w-0 divide-y">
        {questions.map(({ title, answer }) => <details key={title} className="help-faq group/faq">
          <summary className="help-faq-question">
            <span className="min-w-0">{title}</span>
            <ChevronDown className="size-4 shrink-0 text-muted-foreground group-open/faq:rotate-180 motion-safe:transition-transform" aria-hidden="true" />
          </summary>
          <p className="help-faq-answer text-muted-foreground">{answer}</p>
        </details>)}
      </CardContent>
    </Card>
    <Card>
      <CardHeader><h2 className="text-xl font-medium">Debug tracking and sync</h2></CardHeader>
      <CardContent className="grid gap-3">
        <ol className="list-decimal space-y-2 pl-5">
          <li>Run <code>hackai --version</code>. If the command is missing, check the <a href="/downloads" className="underline">installation steps</a> and reopen your terminal.</li>
          <li>In your project folder, run <code>hackai status</code> to check tracking, dashboard sync, and queued uploads.</li>
          <li>Run <code>hackai whoami</code> to check which account the CLI is using. A sync error does not change or revoke the saved key. Sign in again only if you intentionally replaced that key.</li>
          <li>Run <code>hackai sync</code>. If it fails, save the error line and the command that produced it for your report.</li>
        </ol>
      </CardContent>
    </Card>
    <Card>
      <CardHeader><h2 className="text-xl font-medium">Report an issue</h2></CardHeader>
      <CardContent><IssueForm issueUrl="https://github.com/crabby605/hackai/issues/new" /></CardContent>
    </Card>
    <Card>
      <CardHeader><h2 className="text-xl font-medium">Still need help?</h2></CardHeader>
      <CardContent className="grid justify-items-start gap-3">
        <p className="text-muted-foreground">Message crabby605 in Hack Club Slack if you’re still stuck or need to discuss something privately.</p>
        <a className={buttonVariants({ variant: "outline" })} href="https://hackclub.slack.com/app_redirect?channel=U07FEFY2DNC" target="_blank" rel="noreferrer">
          <MessageCircle aria-hidden="true" /> DM crabby605 on Slack <ArrowUpRight aria-hidden="true" />
        </a>
      </CardContent>
    </Card>
  </section>
}
