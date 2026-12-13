import assert from "node:assert/strict"
import test from "node:test"
import { hasNextEpisodePage, weightedHackerScore } from "../app/lib/dashboard-data.mjs"

const episode = (id, group = null) => ({ id, session_group: group })

test("pagination handles empty, partial, and exact pages", () => {
  assert.equal(hasNextEpisodePage([], 10), false)
  assert.equal(hasNextEpisodePage(Array.from({ length: 9 }, (_, i) => episode(String(i))), 10), false)
  assert.equal(hasNextEpisodePage(Array.from({ length: 10 }, (_, i) => episode(String(i))), 10), false)
})

test("pagination counts groups rather than their segments", () => {
  const segments = Array.from({ length: 30 }, (_, i) => episode(String(i), `group-${Math.floor(i / 3)}`))
  assert.equal(hasNextEpisodePage(segments, 10), false)
  assert.equal(hasNextEpisodePage([...segments, episode("30", "group-10")], 10), true)
})

test("pagination keeps ungrouped sessions distinct and supports mixed groups", () => {
  const episodes = [episode("a"), episode("b"), episode("c", "shared"), episode("d", "shared")]
  assert.equal(hasNextEpisodePage(episodes, 3), false)
  assert.equal(hasNextEpisodePage([...episodes, episode("e")], 3), true)
})

test("score is weighted by prompt turns", () => {
  assert.equal(weightedHackerScore([
    { pesdo_score_permille: 900, attempts: 1, human_seconds: 10 },
    { pesdo_score_permille: 600, attempts: 3, human_seconds: 10 },
  ]), 675)
  assert.equal(weightedHackerScore([
    { pesdo_score_permille: 901, attempts: 0, human_seconds: 10 },
    { pesdo_score_permille: 601, attempts: -2, human_seconds: 10 },
  ]), 751)
})

test("missing scores are ignored rather than counted as zero", () => {
  assert.equal(weightedHackerScore([
    { pesdo_score_permille: 800, attempts: 2, human_seconds: 10 },
    { pesdo_score_permille: null, attempts: 100, human_seconds: 10 },
    { attempts: 100, human_seconds: 10 },
  ]), 800)
  assert.equal(weightedHackerScore([]), null)
  assert.equal(weightedHackerScore([{ pesdo_score_permille: null, attempts: 1, human_seconds: 1 }]), null)
})

test("unscored zero-activity episodes do not dilute the score", () => {
  assert.equal(weightedHackerScore([
    { pesdo_score_permille: 800, attempts: 1, human_seconds: 10 },
    { pesdo_score_permille: 0, attempts: 0, human_seconds: 0 },
  ]), 800)
  assert.equal(weightedHackerScore([{ pesdo_score_permille: 0, attempts: 0, human_seconds: 0 }]), null)
  assert.equal(weightedHackerScore([{ pesdo_score_permille: 0, attempts: 1, human_seconds: 0 }]), 0)
  assert.equal(weightedHackerScore([{ pesdo_score_permille: 0, attempts: 0, human_seconds: 1 }]), 0)
})
