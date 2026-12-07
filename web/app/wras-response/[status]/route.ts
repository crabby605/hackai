import { NextResponse } from "next/server"
import { getJsonResult } from "@/app/lib/api"
import wrasCatalogue from "@/app/lib/wras-catalogue.json"

type WrasResponse = { id: string; status: number; reason: string; message: string }
type WrasCatalogueResponse = { responses: WrasResponse[] }
type WrasApiResponse = { status?: number; message?: unknown }
type Viewer = { is_admin: boolean }

const adminTextStatusCodes = new Set([401, 404, 500, 503])
const catalogue = wrasCatalogue as WrasCatalogueResponse

function cleanMessage(status: number): string {
  const matches = catalogue.responses.filter(response => response.status === status)
  if (!matches.length) return "The page could not be loaded. Please try again."
  const index = Math.floor(Date.now() / 30_000) % matches.length
  return matches[index]?.message ?? matches[0]?.message ?? "The page could not be loaded. Please try again."
}

export async function GET(request: Request, context: { params: Promise<{ status: string }> }) {
  const { status: value } = await context.params
  const status = Number(value)
  if (!Number.isInteger(status) || !adminTextStatusCodes.has(status)) {
    return NextResponse.json({ error: "Unsupported status code" }, { status: 400 })
  }

  const viewer = await getJsonResult<Viewer>("/api/v1/me")
  try {
    const suppliedSeed = new URL(request.url).searchParams.get("seed")
    const seed = suppliedSeed && /^[\w-]{1,80}$/.test(suppliedSeed) ? suppliedSeed : crypto.randomUUID()
    const isAdmin = viewer.ok && viewer.data.is_admin
    const query = new URLSearchParams({
      profanity: String(isAdmin),
      safe: String(!isAdmin),
      format: "json",
      seed,
    })
    const response = await fetch(`https://wras.crabby605.workers.dev/v1/${status}?${query}`, {
      cache: "no-store",
      signal: AbortSignal.timeout(2500),
    })
    if (response.ok) {
      const body = await response.json() as WrasApiResponse
      if (body.status === status && typeof body.message === "string" && body.message.length <= 1000) {
        return NextResponse.json({ status, message: body.message }, {
          headers: { "Cache-Control": "private, no-store" },
        })
      }
    }
  } catch {
    // Keep the local clean message available if WRAS is unavailable.
  }

  return NextResponse.json({ status, message: cleanMessage(status) }, {
    headers: { "Cache-Control": "private, no-store" },
  })
}
