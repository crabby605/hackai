"use client"

import { useState } from "react"
import { Accordion, AccordionContent, AccordionItem, AccordionTrigger } from "@/components/ui/accordion"
import { Badge } from "@/components/ui/badge"
import { Card, CardContent } from "@/components/ui/card"
import { transcriptLabel } from "@/app/lib/transcript-codes"
import { LocalizedDateTime } from "@/components/localized-date-time"

export interface EvidenceBundleSummary {
  bundle_id: string
  processor_version: string
  processor_hash: string
  formula_version: string
  generated_at: string
  received_at: string
  event_count: number
  preview_approved: boolean
}

type DerivedEvent = { event_id: string; occurred_at: string; event_kind: string; record: { dialogue?: { user_act?: string | number; agent_state?: string | number; verification?: string | number; ctx_evidence?: boolean; ctx_expectation?: boolean; ctx_location?: boolean; tool_errors?: number }; prompt_features?: { length_bucket?: string; anchor_count_bucket?: string; fullcaps?: boolean }; reason_codes?: string[] } }
type BundleDetail = { events: DerivedEvent[] }

function shortHash(value: string) { return value.length > 16 ? `${value.slice(0, 16)}…` : value }
function title(value: string | undefined) { return value ? value.replaceAll("_", " ") : "—" }

export function EvidenceBundleList({ bundles }: { bundles: EvidenceBundleSummary[] }) {
  const [details, setDetails] = useState<Record<string, BundleDetail | "loading" | "error">>({})
  async function load(bundleId: string) {
    if (details[bundleId]) return
    setDetails((current) => ({ ...current, [bundleId]: "loading" }))
    try {
      const response = await fetch(`/api/v1/evidence-bundles/${encodeURIComponent(bundleId)}`, { credentials: "include" })
      if (!response.ok) throw new Error("load failed")
      const detail = await response.json() as BundleDetail
      setDetails((current) => ({ ...current, [bundleId]: detail }))
    } catch { setDetails((current) => ({ ...current, [bundleId]: "error" })) }
  }

  return <Accordion className="space-y-3" onValueChange={(value) => { if (typeof value === "string") void load(value) }}>
    {bundles.map((bundle) => <AccordionItem key={bundle.bundle_id} value={bundle.bundle_id}><Card size="sm"><CardContent><AccordionTrigger><span><b className="block text-base"><LocalizedDateTime value={bundle.generated_at} /></b><span className="mt-1 block text-xs text-muted-foreground">{bundle.event_count} derived events · processor {bundle.processor_version} · {shortHash(bundle.processor_hash)}</span></span><Badge variant={bundle.preview_approved ? "secondary" : "outline"}>{bundle.preview_approved ? "Approved" : "Recorded"}</Badge></AccordionTrigger><AccordionContent><div className="pt-2"><p className="mb-3 text-xs text-muted-foreground">Privacy-safe transcript encoding. Prompts, code, paths, and tool output are not included.</p><Trace detail={details[bundle.bundle_id]} /></div></AccordionContent></CardContent></Card></AccordionItem>)}
  </Accordion>
}

function Trace({ detail }: { detail: BundleDetail | "loading" | "error" | undefined }) {
  if (!detail || detail === "loading") return <p className="text-sm text-muted-foreground">Loading derived trace…</p>
  if (detail === "error") return <p className="text-sm text-destructive">Couldn’t load this derived trace.</p>
  return <div className="space-y-2">{detail.events.map((event) => { const dialogue = event.record.dialogue; const prompt = event.record.prompt_features; return <div className="rounded-lg border border-border p-3" key={event.event_id}><div className="flex flex-wrap items-center gap-2"><Badge variant="outline">{title(event.event_kind)}</Badge><span className="text-xs text-muted-foreground"><LocalizedDateTime value={event.occurred_at} /></span></div>{dialogue && <div className="mt-2 flex flex-wrap gap-1.5"><Badge variant="secondary">U: {title(transcriptLabel("user_act", dialogue.user_act))}</Badge><Badge variant="secondary">A: {title(transcriptLabel("agent_state", dialogue.agent_state))}</Badge><Badge variant="outline">{title(transcriptLabel("verification", dialogue.verification))}</Badge>{dialogue.ctx_evidence && <Badge variant="outline">evidence</Badge>}{dialogue.ctx_expectation && <Badge variant="outline">expectation</Badge>}{dialogue.ctx_location && <Badge variant="outline">location</Badge>}</div>}{prompt && <p className="mt-2 text-xs text-muted-foreground">Prompt shape: {title(prompt.length_bucket)} · anchors {title(prompt.anchor_count_bucket)}{prompt.fullcaps ? " · fullcaps" : ""}</p>}{event.record.reason_codes && <p className="mt-2 text-xs text-muted-foreground">Signals: {event.record.reason_codes.map(title).join(", ")}</p>}</div> })}</div>
}
