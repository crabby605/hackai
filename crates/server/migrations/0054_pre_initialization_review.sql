ALTER TABLE projects
    ADD COLUMN tracking_initialized_at TIMESTAMPTZ;

-- For existing projects, the first successfully received session batch is the
-- best server-observed initialization boundary available in historical data.
UPDATE projects p
SET tracking_initialized_at = COALESCE(
    (SELECT MIN(b.created_at)
     FROM productive_episodes e
     JOIN processed_batches b ON b.user_id = e.user_id AND b.batch_id = e.batch_id
     WHERE e.project_id = p.id),
    now()
);

ALTER TABLE projects
    ALTER COLUMN tracking_initialized_at SET DEFAULT now(),
    ALTER COLUMN tracking_initialized_at SET NOT NULL;

ALTER TABLE productive_episodes
    ADD COLUMN pre_init_review_status TEXT NOT NULL DEFAULT 'not_applicable'
        CHECK (pre_init_review_status IN ('not_applicable', 'pending', 'approved', 'rejected')),
    ADD COLUMN pre_init_candidate_credit_seconds BIGINT NOT NULL DEFAULT 0
        CHECK (pre_init_candidate_credit_seconds >= 0);

UPDATE productive_episodes e
SET pre_init_review_status = 'pending',
    pre_init_candidate_credit_seconds = LEAST(e.credited_seconds, e.human_edit_seconds),
    credited_seconds = 0
FROM projects p
WHERE p.id = e.project_id
  AND e.started_at < p.tracking_initialized_at
  AND LEAST(e.credited_seconds, e.human_edit_seconds) > 0;

UPDATE rollups r
SET credited_seconds = GREATEST(0, r.credited_seconds - held.seconds)
FROM (
    SELECT user_id, project_id, started_at::date AS day, SUM(pre_init_candidate_credit_seconds)::BIGINT AS seconds
    FROM productive_episodes
    WHERE pre_init_review_status = 'pending'
    GROUP BY user_id, project_id, started_at::date
) held
WHERE r.user_id = held.user_id AND r.project_id = held.project_id AND r.day = held.day;

UPDATE rollups r
SET credited_seconds = GREATEST(0, r.credited_seconds - held.seconds)
FROM (
    SELECT user_id, started_at::date AS day, SUM(pre_init_candidate_credit_seconds)::BIGINT AS seconds
    FROM productive_episodes
    WHERE pre_init_review_status = 'pending'
    GROUP BY user_id, started_at::date
) held
WHERE r.user_id = held.user_id AND r.project_id IS NULL AND r.day = held.day;

CREATE INDEX productive_episodes_pre_init_review_idx
    ON productive_episodes (started_at DESC, id)
    WHERE pre_init_review_status = 'pending';
