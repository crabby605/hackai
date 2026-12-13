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
