CREATE VIEW project_activity_days AS
WITH synced AS (
    SELECT user_id, project_id, (ended_at AT TIME ZONE 'UTC')::date AS day,
        SUM(credited_seconds * outcome_factor_permille / 1000)::bigint AS credited_seconds,
        SUM(human_edit_seconds)::bigint AS human_seconds,
        SUM(agent_edit_seconds)::bigint AS agent_seconds
    FROM productive_episodes
    GROUP BY user_id, project_id, (ended_at AT TIME ZONE 'UTC')::date
)
SELECT user_id, project_id, day, credited_seconds, human_seconds, agent_seconds
FROM synced
UNION ALL
SELECT r.user_id, r.project_id, r.day, r.credited_seconds, r.human_seconds, r.agent_seconds
FROM rollups r
WHERE NOT EXISTS (
    SELECT 1 FROM synced s
    WHERE s.user_id = r.user_id AND s.project_id = r.project_id AND s.day = r.day
);
