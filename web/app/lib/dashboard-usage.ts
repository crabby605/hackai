export interface DashboardUsageDay {
  day: string
  human_seconds: number
  agent_seconds: number
  credited_seconds: number
  pending_review_seconds?: number
}

export interface DashboardUsageHour {
  hour: string
  active_minutes: number
}

export interface DashboardUsageSession {
  id: string
  project: string
  title: string
  harness: string
  started_at: string
  human_seconds: number
  agent_seconds: number
  credited_seconds: number
  pending_review_seconds?: number
  pre_init_review_status?: "not_applicable" | "pending" | "approved" | "rejected"
  hacker_score_permille: number | null
}

export interface DashboardEpisode {
  id: string
  session_group?: string | null
  started_at: string
  human_seconds: number
  agent_seconds: number
  attempts: number
  resolved: boolean
  credited_seconds: number
  pre_init_review_status?: "not_applicable" | "pending" | "approved" | "rejected"
  pending_review_seconds?: number
  pesdo_score_permille: number | null
  session_titles?: string[]
  harness?: string | null
  project_name?: string | null
}

export interface DashboardHarnessUsage {
  harness: string
  credited_seconds: number
  session_count: number
}

export interface DashboardProjectUsage {
  id?: number
  name: string
  credited_seconds: number
  session_count?: number
  hacker_score_permille: number | null
  main_language: string | null
  auxiliary_languages: string[]
}

export interface DashboardComparisonSession {
  id: string
  title: string
  harness: string
  started_at: string
  human_seconds: number
  credited_seconds: number
  attempts: number
  resolved: boolean
  hacker_score_permille: number | null
}

export interface DashboardUsage {
  human_seconds: number
  agent_seconds: number
  credited_seconds: number
  pending_review_seconds?: number
  session_count: number
  prompt_count: number
  hacker_score_permille: number | null
  main_language: string | null
  auxiliary_languages: string[]
  days: DashboardUsageDay[]
  hours?: DashboardUsageHour[]
  sessions: DashboardUsageSession[]
  harnesses: DashboardHarnessUsage[]
  projects: DashboardProjectUsage[]
  comparison: { latest: DashboardComparisonSession | null; previous: DashboardComparisonSession | null }
}
