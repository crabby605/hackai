import assert from "node:assert/strict"
import test from "node:test"
import { hasNextEpisodePage, mergeSessions, weightedHackerScore } from "../app/lib/dashboard-data.mjs"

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

test("blocks of one session merge into one row and other sessions stay separate", () => {
  const block = (id, group, hour, extra = {}) => ({ id, session_group: group, started_at: `2026-12-15T${hour}:00:00Z`, human_seconds: 60, agent_seconds: 10, credited_seconds: 90, attempts: 1, resolved: false, pesdo_score_permille: 500, ...extra })
  const merged = mergeSessions([
    block("1", "a", "08", { session_titles: ["Fix login"], pre_init_review_status: "pending", pending_review_seconds: 30 }),
    block("2", "a", "10", { resolved: true, attempts: 3, pesdo_score_permille: 900 }),
    block("3", null, "09"), block("4", null, "07"),
  ])
  assert.deepEqual(merged.map(session => session.id), ["2", "3", "4"])
  assert.deepEqual(merged[0].session_titles, ["Fix login"])
  assert.equal(merged[0].credited_seconds, 120)
  assert.equal(merged[0].attempts, 4)
  assert.equal(merged[0].resolved, true)
  assert.equal(merged[0].pending_review_seconds, 30)
  assert.equal(merged[0].pre_init_review_status, "pending")
  assert.equal(merged[0].pesdo_score_permille, 800)
})
