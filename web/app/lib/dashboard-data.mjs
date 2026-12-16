/** @param {Array<{ session_group?: string | null, id: string }>} episodes @param {number} size */
export function hasNextEpisodePage(episodes, size) {
  return new Set(episodes.map(episode => episode.session_group ?? episode.id)).size > size
}

/** @param {Array<{ pesdo_score_permille?: number | null, attempts: number, human_seconds: number }>} episodes */
export function weightedHackerScore(episodes) {
  let total = 0
  let weight = 0
  for (const episode of episodes) {
    const score = episode.pesdo_score_permille
    if (score == null || (score === 0 && episode.attempts <= 0 && episode.human_seconds <= 0)) continue
    const turns = Math.max(episode.attempts, 1)
    total += score * turns
    weight += turns
  }
  return weight > 0 ? Math.round(total / weight) : null
}

/**
 * Joins the activity blocks of one session into a single row, newest first.
 * The API decides which blocks share a session_group.
 * @template {import("./dashboard-usage").DashboardEpisode} T
 * @param {T[]} episodes
 * @returns {T[]}
 */
export function mergeSessions(episodes) {
  /** @type {Map<string, T[]>} */
  const groups = new Map()
  for (const episode of [...episodes].sort((a, b) => b.started_at.localeCompare(a.started_at))) {
    const key = episode.session_group ?? episode.id
    groups.set(key, [...(groups.get(key) ?? []), episode])
  }
  return [...groups.values()].map(blocks => {
    /** @param {(block: T) => number} value */
    const sum = value => blocks.reduce((total, block) => total + value(block), 0)
    const pending = sum(block => block.pre_init_review_status === "pending" ? Math.min(block.pending_review_seconds ?? 0, block.human_seconds) : 0)
    return {
      ...blocks[0],
      session_titles: blocks.find(block => block.session_titles?.[0])?.session_titles ?? [],
      human_seconds: sum(block => block.human_seconds),
      agent_seconds: sum(block => block.agent_seconds),
      credited_seconds: sum(block => Math.min(block.credited_seconds, block.human_seconds)),
      attempts: sum(block => block.attempts),
      pending_review_seconds: pending,
      pre_init_review_status: pending > 0 ? "pending" : blocks[0].pre_init_review_status,
      pesdo_score_permille: weightedHackerScore(blocks),
    }
  })
}
