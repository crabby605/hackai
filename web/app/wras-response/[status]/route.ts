import { NextResponse } from "next/server"
import { getJsonResult } from "@/app/lib/api"
import wrasCatalogue from "@/app/lib/wras-catalogue.json"

type WrasResponse = { id: string; status: number; reason: string; message: string }
type WrasCatalogueResponse = { responses: WrasResponse[] }
type Viewer = { is_admin: boolean; is_ultra_admin?: boolean }

const adminTextStatusCodes = new Set([401, 404, 500, 503])
const catalogue = wrasCatalogue as WrasCatalogueResponse

function cleanMessage(status: number): string {
  const matches = catalogue.responses.filter(response => response.status === status)
  if (!matches.length) return "The page could not be loaded. Please try again."
  const index = Math.floor(Date.now() / 30_000) % matches.length
  return matches[index]?.message ?? matches[0]?.message ?? "The page could not be loaded. Please try again."
}

function responseMessage(payload: unknown, status: number, isAdmin: boolean): string | null {
  const containers: unknown[] = [payload]
  if (payload && typeof payload === "object") {
    const object = payload as Record<string, unknown>
    for (const key of ["data", "response", "result", "entry"]) {
      const nested = object[key]
      if (nested && typeof nested === "object") containers.push(nested)
    }
  }
  const messageKeys = isAdmin
    ? ["explicit_message", "explicitMessage", "explicit_text", "explicitText", "explicit", "message", "text"]
    : ["clean_message", "cleanMessage", "clean_text", "cleanText", "clean", "message", "text"]
  for (const candidate of containers) {
    if (!candidate || typeof candidate !== "object") continue
    const object = candidate as Record<string, unknown>
    const entryStatus = object.requested_status ?? object.requestedStatus ?? object.status_code ?? object.requested_code
    if (typeof entryStatus === "number" && entryStatus !== status) continue
    if (!isAdmin && (object.workplace_safe === false || object.workplaceSafe === false || object.safe_for_work === false)) continue
    for (const key of messageKeys) {
      const value = object[key]
      if (typeof value === "string" && value.trim().length > 0 && value.length <= 1000) return value.trim()
    }
  }
  return null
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
    const isAdmin = viewer.ok && (viewer.data.is_admin || Boolean(viewer.data.is_ultra_admin))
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
      const message = responseMessage(await response.json() as unknown, status, isAdmin)
      if (message) {
        return NextResponse.json({ status, message }, {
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
