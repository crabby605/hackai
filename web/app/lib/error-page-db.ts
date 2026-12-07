import wrasCatalogue from "./wras-catalogue.json"

export type ErrorPageRecord = {
  status: number
  eyebrow: string
  title: [string, string]
  description: string
  action: string
}

type WrasResponse = { id: string; status: number; reason: string; message: string }
const responses = wrasCatalogue.responses as WrasResponse[]

function entries(status: number, title: [string, string], action: string): ErrorPageRecord[] {
  return responses
    .filter(response => response.status === status)
    .map(response => ({
      status,
      eyebrow: `${status} · ${response.reason}`,
      title,
      description: response.message,
      action,
    }))
}

// Public pages only use the clean, workplace-safe fields from WRAS's versioned
// catalogue. Explicit messages are fetched through an admin-checked route.
export const errorPageDb = {
  notFound: entries(404, ["Page not", "found."], "Back to HackAI"),
  unauthorized: entries(401, ["Sign in", "to continue."], "Sign in"),
  unavailable: entries(503, ["Service temporarily", "unavailable."], "Try again"),
  error: entries(500, ["Something", "went wrong."], "Try again"),
} as const satisfies Record<string, readonly ErrorPageRecord[]>

export function rotatingErrorPage(records: readonly ErrorPageRecord[]): ErrorPageRecord {
  const index = Math.floor(Date.now() / 30_000) % records.length
  return records[index] ?? records[0] ?? {
    status: 500,
    eyebrow: "500 · Internal Server Error",
    title: ["Something", "went wrong."],
    description: "The page could not be loaded. Please try again.",
    action: "Try again",
  }
}
