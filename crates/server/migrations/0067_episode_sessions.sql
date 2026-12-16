-- The CLI uploads one activity block per stretch of work (30 idle minutes ends
-- a block). People think of those blocks as one session, so this view joins
-- blocks of the same harness session unless 4+ hours passed between them.
-- session_id is the id of the first block. Every window partitions by user_id so
-- a user_id filter is pushed down to the index.
CREATE VIEW productive_episode_sessions AS
SELECT id AS episode_id, user_id,
       FIRST_VALUE(id) OVER (PARTITION BY user_id, project_id, session_group, ungrouped_id, session_number ORDER BY started_at, id) AS session_id
FROM (
    SELECT id, user_id, project_id, session_group, ungrouped_id, started_at,
           COUNT(*) FILTER (WHERE started_at - previous_end >= interval '4 hours')
               OVER (PARTITION BY user_id, project_id, session_group, ungrouped_id ORDER BY started_at, id) AS session_number
    FROM (
        SELECT id, user_id, project_id, session_group, started_at,
               CASE WHEN session_group IS NULL THEN id END AS ungrouped_id,
               MAX(ended_at) OVER (PARTITION BY user_id, project_id, session_group, CASE WHEN session_group IS NULL THEN id END
                                   ORDER BY started_at, id ROWS BETWEEN UNBOUNDED PRECEDING AND 1 PRECEDING) AS previous_end
        FROM productive_episodes
    ) blocks
) numbered;
