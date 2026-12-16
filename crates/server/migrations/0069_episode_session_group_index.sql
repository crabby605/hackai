-- Sync looks up overlapping blocks of one session for every uploaded block.
CREATE INDEX productive_episodes_session_group_idx
    ON productive_episodes (user_id, project_id, session_group, started_at);
