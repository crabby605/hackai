import { ArrowRight, ArrowUpRight, ChartNoAxesCombined, Fingerprint, GitBranch } from "lucide-react"
import { Button, buttonVariants } from "@/components/ui/button"
import { cn } from "@/lib/utils"
import { LandingSessionDemo } from "@/components/landing-session-demo"
import { TechnologyMark } from "@/components/technology-mark"

const harnesses = [
  { name: "Claude Code", detail: "Hooks + local session history", accent: "#D97757" },
  { name: "Codex", detail: "Hooks + local session history", accent: "#10A37F" },
  { name: "GitHub Copilot CLI", detail: "Prompt, tool, and session hooks", accent: "#8B5CF6" },
  { name: "Cline", detail: "Workspace hooks on macOS and Linux", accent: "#7C5CFC" },
  { name: "Roo Code", detail: "MCP tools for annotations and stats", accent: "#E5484D" },
  { name: "Gemini CLI", detail: "MCP + local history import", accent: "#8E75FF" },
  { name: "OpenCode", detail: "Plugin hooks + local session database", accent: "#55A6A0" },
  { name: "Aider", detail: "CLI wrapper + conversation import", accent: "#E8A23A" },
  { name: "Cursor", detail: "Prompt, tool, subagent, and session hooks", accent: "#7C9BFF" },
  { name: "Windsurf", detail: "Prompt and code edit hooks", accent: "#21A6C7" },
]

const features = [
  { icon: ChartNoAxesCombined, title: "See the work behind the output.", text: "Bring recorded sessions together by project. Review human activity, agent time, and the iterations along the way." },
  { icon: GitBranch, title: "Follow the process.", text: "Explore derived session summaries to see how you directed, revised, and verified your work." },
  { icon: Fingerprint, title: "Keep your work yours.", text: "Raw prompts and tool output stay on your device. Dashboard sync sends derived records; use local-only tracking to keep everything on your device." },
]

export function MarketingHome() {
  const primary = cn(buttonVariants({ size: "lg" }), "min-h-11 px-5")

  return <div className="marketing-home w-full min-w-0 bg-background text-foreground">
    <a href="#main-content" className="sr-only focus:not-sr-only focus:absolute focus:z-50 focus:bg-background focus:p-4">Skip to content</a>
    <header className="mx-auto flex min-h-20 max-w-6xl flex-wrap items-center justify-between gap-4 border-b border-border px-5 py-4 sm:px-8">
      <a href="/landing" aria-label="HackAI home" className="text-xl font-semibold tracking-tight">Hack<span className="text-muted-foreground">AI</span><span className="ml-1 text-muted-foreground">_</span></a>
      <nav aria-label="Main navigation" className="flex items-center gap-4 text-sm sm:gap-7">
        <a href="#harnesses" className="text-muted-foreground transition-colors hover:text-foreground">Harnesses</a>
        <a href="/downloads" className="hidden text-muted-foreground transition-colors hover:text-foreground sm:inline-flex">Downloads</a>
        <a href="/login" className={cn(buttonVariants({ variant: "outline" }), "min-h-10 px-4")}>Sign in <ArrowUpRight aria-hidden="true" /></a>
      </nav>
    </header>

    <main id="main-content" className="mx-auto max-w-6xl px-5 sm:px-8">
      <section className="landing-intro" aria-labelledby="hero-heading">
        <div className="landing-intro-copy">
        <h1 id="hero-heading" className="landing-display">Build with AI.<br /><span className="text-muted-foreground">Know what it takes.</span></h1>
        <p className="mt-5 max-w-md text-base leading-relaxed text-muted-foreground sm:text-lg">See the time you spent building and the time your agent spent running. Bring sessions together across projects while raw conversations stay on your machine.</p>
        <div className="mt-8 flex flex-wrap gap-3">
          <Button render={<a href="/downloads" />} nativeButton={false} size="lg" className="landing-install">Install the CLI <ArrowRight aria-hidden="true" /></Button>
          <Button render={<a href="/login" />} nativeButton={false} variant="outline" size="lg" className="min-h-12 rounded-full px-5">Open dashboard</Button>
        </div>
        </div>
        <LandingSessionDemo />
      </section>

      <section id="features" aria-label="Why HackAI" className="grid scroll-mt-8 gap-8 py-16 sm:grid-cols-3 sm:gap-10 sm:py-20">
        {features.map(({ icon: Icon, title, text }) => <article key={title}><Icon className="mb-5 size-5 text-muted-foreground" aria-hidden="true" /><h2 className="text-base font-medium leading-7">{title}</h2><p className="mt-3 text-sm leading-7 text-muted-foreground">{text}</p></article>)}
      </section>

      <section id="harnesses" aria-labelledby="harness-heading" className="scroll-mt-8 border-y border-border py-14 sm:py-20">
        <div className="max-w-2xl"><h2 id="harness-heading" className="text-3xl font-semibold tracking-tight sm:text-4xl">Supported coding agents</h2><p className="mt-5 text-base leading-8 text-muted-foreground">See what HackAI can track or import from each agent.</p></div>
        <ul className="mt-9 grid list-none grid-cols-1 gap-3 p-0 min-[400px]:grid-cols-2 lg:grid-cols-5">
          {harnesses.map(({ name, detail, accent }) => <li key={name}><a href="/downloads#setup" aria-label={`${name}: view CLI setup`} style={{ "--harness-accent": accent } as React.CSSProperties} className="harness-card group flex h-full flex-col gap-5 rounded-lg border border-border bg-[#111] p-5 focus-visible:outline-2 focus-visible:outline-offset-4 focus-visible:outline-white"><div className="flex items-center justify-between"><span className="harness-logo"><TechnologyMark kind="harness" value={name} className="size-6"/></span><ArrowUpRight className="size-4 text-muted-foreground transition-colors group-hover:text-foreground" aria-hidden="true" /></div><div><h3 className="text-sm font-medium">{name}</h3><p className="mt-2 text-xs leading-5 text-muted-foreground">{detail}</p></div></a></li>)}
        </ul>
        <p className="mt-5 max-w-2xl text-xs leading-6 text-muted-foreground">Tracking starts with <code>hackai track --dashboard</code>. Aider runs through the HackAI CLI wrapper; imported Aider history does not include precise per-turn timing.</p>
      </section>

      <section aria-labelledby="start-heading" className="flex flex-col items-start justify-between gap-7 py-16 sm:flex-row sm:items-center sm:py-20"><div><h2 id="start-heading" className="text-2xl font-semibold sm:text-3xl">Set up HackAI</h2><p className="mt-3 text-sm leading-7 text-muted-foreground">Install the CLI, choose a project, and start collecting locally.</p></div><a href="/downloads" className={primary}>Install the CLI <ArrowRight aria-hidden="true" /></a></section>
    </main>
    <footer className="mx-auto flex max-w-6xl flex-wrap items-center justify-between gap-4 border-t border-border px-5 py-7 text-xs text-muted-foreground sm:px-8"><span>HackAI</span><div className="flex gap-6"><a href="#harnesses" className="hover:text-foreground">Harnesses</a><a href="/downloads" className="hover:text-foreground">CLI setup</a><a href="/help" className="hover:text-foreground">Get help</a><a href="/login" className="hover:text-foreground">Sign in</a></div></footer>
  </div>
}
