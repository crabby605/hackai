-- Repeated syncs previously appended identical advisory annotations because
-- the local JSONL history was resent on every request. Scope synced records to
-- a project, keep the most useful exact duplicate, then make future retries
-- idempotent. Direct annotation API records keep a NULL project ID.
ALTER TABLE annotations
    ADD COLUMN project_id BIGINT REFERENCES projects(id) ON DELETE CASCADE;

WITH ranked AS (
    SELECT id,
           row_number() OVER (
               PARTITION BY user_id, COALESCE(project_id, 0), session_key, label, evidence
               ORDER BY applied DESC, discount_permille DESC, created_at ASC, id ASC
           ) AS duplicate_rank
    FROM annotations
)
DELETE FROM annotations AS annotation
USING ranked
WHERE annotation.id = ranked.id
  AND ranked.duplicate_rank > 1;

CREATE UNIQUE INDEX annotations_sync_dedupe_idx
    ON annotations (user_id, (COALESCE(project_id, 0)), session_key, label, evidence)
    WHERE octet_length(session_key) <= 128 AND octet_length(evidence) <= 1_024;
