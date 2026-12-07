"use client"
import { Button } from "@/components/ui/button"
import { errorPageDb, rotatingErrorPage } from "@/app/lib/error-page-db"
import { WrasStatusMessage } from "@/components/wras-status-message"
export default function Error({ reset }: { error: Error & { digest?: string }; reset: () => void }) {
  const page = rotatingErrorPage(errorPageDb.error)
  return <section className="state-card"><p className="eyebrow">{page.eyebrow}</p><h1>{page.title[0]}<br /><em>{page.title[1]}</em></h1><WrasStatusMessage status={page.status} initial={page.description} /><Button onClick={() => reset()}>{page.action} <span>→</span></Button></section>
}
