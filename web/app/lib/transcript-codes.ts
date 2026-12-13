// Stable numeric codes used by the sync wire format. The server decodes these
// to labels before storing them, but the UI still normalizes defensively so a
// numeric value can never leak into the dashboard.
const LABELS = {
  user_act: [
    "specify",
    "nudge",
    "report_failure",
    "steer",
    "decide",
    "approve",
    "reject_or_revert",
    "interrupt",
    "ask_to_understand",
    "meta",
    "prompt",
  ],
  agent_state: [
    "awaiting_response",
    "asked",
    "planned",
    "explained",
    "edited_green",
    "edited_red",
    "edited_unverified",
    "claimed_done_unverified",
    "tool_error",
    "blocked",
    "looping",
  ],
  new_information: ["none", "low", "medium", "high"],
  verification: ["green", "red", "unverified", "not_applicable"],
} as const

export type TranscriptField = keyof typeof LABELS

export function transcriptLabel(
  field: TranscriptField,
  value: string | number | null | undefined,
): string {
  if (value === null || value === undefined || value === "") return "—"
  if (typeof value === "number") return LABELS[field][value] ?? String(value)
  return value
}
