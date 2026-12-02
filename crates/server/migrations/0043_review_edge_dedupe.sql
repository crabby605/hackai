-- NULL related_user_id values are distinct in ordinary PostgreSQL unique
-- constraints. Keep evidence-only review edges idempotent when no related
-- account is known.
WITH ranked AS (
    SELECT id,
           row_number() OVER (
               PARTITION BY case_id, edge_type, subject_value
               ORDER BY observed_at DESC, id DESC
           ) AS position
    FROM review_case_edges
    WHERE related_user_id IS NULL
)
DELETE FROM review_case_edges e
USING ranked r
WHERE e.id = r.id AND r.position > 1;

CREATE UNIQUE INDEX review_case_edges_without_related_user_unique
    ON review_case_edges (case_id, edge_type, subject_value)
    WHERE related_user_id IS NULL;
