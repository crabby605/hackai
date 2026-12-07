"use client"

import { FirstSync } from "./first-sync"
import { useState } from "react"
import Link from "next/link"
import { Badge } from "@/components/ui/badge"
import { Button, buttonVariants } from "@/components/ui/button"
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card"

export type ReleaseInfo = {
  version: string | null
  releaseUrl: string
  unixInstaller: string
  windowsInstaller: string
  assets: string[]
}

const systems = {
  macOS: { architectures: "Apple Silicon and Intel", assetPrefix: "hackai-macos-" },
  Linux: { architectures: "x86_64 and ARM64", assetPrefix: "hackai-linux-" },
  Windows: { architectures: "Windows x64 · PowerShell", assetPrefix: "hackai-windows-" },
} as const

type System = keyof typeof systems
type InstallMethod = "installer" | "homebrew" | "scoop"

function CopyCommand({ value }: { value: string }) {
  const [status, setStatus] = useState("")
  async function copy() {
    try {
      await navigator.clipboard.writeText(value)
      setStatus("Copied")
    } catch {
      setStatus("Select and copy the command.")
    }
  }
  return <div className="space-y-2">
    <pre className="download-command overflow-x-auto"><code>{value}</code></pre>
    <div className="flex items-center gap-2"><Button size="sm" variant="outline" onClick={copy}>Copy command</Button><span className="text-sm text-muted-foreground" role="status">{status}</span></div>
  </div>
}

export function DownloadSetup({ release, signedIn, firstSync, initiallySynced }: { release: ReleaseInfo; signedIn: boolean; firstSync: boolean; initiallySynced: boolean }) {
  const [system, setSystem] = useState<System>("macOS")
  const [installMethod, setInstallMethod] = useState<InstallMethod>("installer")
  const [authMethod, setAuthMethod] = useState<"browser" | "key">("browser")
  const [key, setKey] = useState("")
  const [busy, setBusy] = useState(false)
  const [message, setMessage] = useState("")

  const tag = release.version
  const supportedAssets = release.assets.filter(asset => asset.startsWith(systems[system].assetPrefix) && !asset.endsWith(".sha256"))
  const unixVersion = tag ? ` -s -- --version ${tag}` : ""
  const command = system === "Windows"
    ? installMethod === "scoop"
      ? "scoop bucket add hackai https://github.com/crabby605/scoop-hackai\nscoop install hackai"
      : `irm ${release.windowsInstaller} | iex`
    : system === "macOS" && installMethod === "homebrew"
      ? "brew trust --formula crabby605/hackai/hackai && brew install crabby605/hackai/hackai"
      : `curl -fsSL ${release.unixInstaller} | bash${unixVersion}`

  const installOptions: { id: InstallMethod; label: string }[] = system === "macOS"
    ? [{ id: "installer", label: "One-line installer" }, { id: "homebrew", label: "Homebrew" }]
    : system === "Windows"
      ? [{ id: "installer", label: "PowerShell" }, { id: "scoop", label: "Scoop" }]
      : [{ id: "installer", label: "One-line installer" }]

  async function revealKey() {
    setBusy(true)
    setMessage("")
    try {
      const existing = await fetch("/api/v1/me/api-key", { cache: "no-store", credentials: "same-origin" })
      if (!existing.ok) throw new Error(existing.status === 401 ? "Sign in again to create an API key." : "Couldn’t check API key status.")
      const { has_key } = await existing.json() as { has_key: boolean }
      if (has_key && !window.confirm("Replace your active API key? Existing CLI sessions using it will need to reconnect.")) return
      const response = await fetch("/api/v1/me/api-key", { method: "POST", cache: "no-store", credentials: "same-origin" })
      if (!response.ok) throw new Error("Couldn’t create an API key.")
      const { api_key } = await response.json() as { api_key?: string }
      if (!api_key) throw new Error("The server returned no key.")
      setKey(api_key)
    } catch (error) {
      setMessage(error instanceof Error ? error.message : "Couldn’t create an API key.")
    } finally {
      setBusy(false)
    }
  }

  function downloadConfig() {
    if (!key) return
    const file = new Blob([`api_key=${key}\nserver_url=${window.location.origin}\n`], { type: "text/plain" })
    const url = URL.createObjectURL(file)
    const link = document.createElement("a")
    link.href = url
    link.download = ".hackai.cfg"
    link.click()
    window.setTimeout(() => URL.revokeObjectURL(url), 1000)
  }

  return <section id="setup" className="mx-auto grid w-[calc(100%_-_2rem)] max-w-3xl gap-4 pb-12">
    <Card>
      <CardHeader>
        <div className="flex flex-wrap items-center gap-2">
          <CardTitle>1. Install the CLI</CardTitle>
          {tag && <Badge variant="secondary">{tag}</Badge>}
        </div>
        <CardDescription>Choose your operating system.</CardDescription>
      </CardHeader>
      <CardContent className="space-y-4">
        <div className="flex flex-wrap gap-2" role="group" aria-label="Operating system">
          {(Object.keys(systems) as System[]).map(option => <Button key={option} size="sm" aria-pressed={system === option} variant={system === option ? "default" : "outline"} onClick={() => { setSystem(option); setInstallMethod("installer") }}>{option}</Button>)}
        </div>
        <p className="text-sm text-muted-foreground">{systems[system].architectures}</p>
        {installOptions.length > 1 && <div className="flex flex-wrap items-center gap-2" role="group" aria-label="Install method">
          <span className="text-sm text-muted-foreground">Install with</span>
          {installOptions.map(option => <Button key={option.id} size="sm" aria-pressed={installMethod === option.id} variant={installMethod === option.id ? "default" : "outline"} onClick={() => setInstallMethod(option.id)}>{option.label}</Button>)}
        </div>}
        {tag && supportedAssets.length === 0 ? <p>This release has no binary for {system}. <a className="underline" href={release.releaseUrl}>See release assets</a>.</p> : <CopyCommand value={command} />}
        {system === "Windows" && <p className="text-sm text-muted-foreground">WinGet listing is awaiting Microsoft review. The PowerShell installer and Scoop package are ready now.</p>}
        <div className="flex flex-wrap gap-3 text-sm">
          {(system === "Windows" || !tag) && <a className="underline" href={system === "Windows" ? release.windowsInstaller : release.unixInstaller}>View installer script</a>}
          <a className="underline" href={release.releaseUrl}>Release notes and binaries</a>
          <span className="text-muted-foreground">Verify with <code>hackai --version</code></span>
        </div>
      </CardContent>
    </Card>

    <Card>
      <CardHeader><CardTitle>2. Connect this project</CardTitle><CardDescription>Run the setup commands from the folder you want to track.</CardDescription></CardHeader>
      <CardContent className="space-y-4">
        <div className="flex flex-wrap gap-2" role="group" aria-label="Sign-in method">
          <Button size="sm" aria-pressed={authMethod === "browser"} variant={authMethod === "browser" ? "default" : "outline"} onClick={() => setAuthMethod("browser")}>Browser login</Button>
          <Button size="sm" aria-pressed={authMethod === "key"} variant={authMethod === "key" ? "default" : "outline"} onClick={() => setAuthMethod("key")}>API key</Button>
        </div>
        {authMethod === "browser" ? <>
          <CopyCommand value="hackai login" />
          <p className="text-sm text-muted-foreground">Approve the device in your browser, then return to your terminal.</p>
        </> : signedIn ? <>
          {!key ? <Button disabled={busy} onClick={revealKey}>{busy ? "Creating…" : "Generate and show API key"}</Button> : <>
            <div><p className="text-sm font-medium">Your API key</p><code className="block break-all rounded-md border p-3">{key}</code></div>
            <Button onClick={downloadConfig}>Download .hackai.cfg</Button>
            <p className="text-sm text-muted-foreground">Move the file to your project root and run <code>hackai track</code>. The CLI excludes it locally when it isn’t already tracked by Git. Treat the key like a password.</p>
          </>}
          {message && <p className="text-sm text-destructive" role="alert">{message}</p>}
        </> : <Link className={buttonVariants()} href="/login?and=%2Fdownloads">Sign in to create an API key</Link>}
      </CardContent>
    </Card>

    <Card>
      <CardHeader><CardTitle>3. Track a folder and sync</CardTitle><CardDescription>Open a terminal in the Git project folder you want to track, then run these commands.</CardDescription></CardHeader>
      <CardContent className="space-y-4">
        <CopyCommand value={"hackai track --dashboard\nhackai whoami\nhackai sync"} />
        <p className="text-sm text-muted-foreground">Tracking starts a background worker when your system scheduler is available.</p>
        {firstSync ? <FirstSync initiallySynced={initiallySynced} /> : <Link href="/dashboard" className={buttonVariants({ variant: "outline" })}>Open dashboard</Link>}
      </CardContent>
    </Card>
  </section>
}
