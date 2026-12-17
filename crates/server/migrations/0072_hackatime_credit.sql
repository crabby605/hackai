-- Time Hackatime recorded, in blocks split at 30 idle minutes. Sessions with
-- credit_source 'hackatime' are derived from these after removing overlap.
CREATE TABLE hackatime_blocks (
    user_id BIGINT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    project_id BIGINT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    started_at TIMESTAMPTZ NOT NULL,
    ended_at TIMESTAMPTZ NOT NULL,
    spans TSTZMULTIRANGE NOT NULL,
    -- Hackatime's total for the block without AI coding.
    human_seconds BIGINT NOT NULL CHECK (human_seconds >= 0),
    PRIMARY KEY (project_id, started_at)
);
CREATE INDEX hackatime_blocks_user_idx ON hackatime_blocks (user_id, started_at);

ALTER TABLE projects
    ADD COLUMN hackatime_checked_at TIMESTAMPTZ,
    ADD COLUMN hackatime_status TEXT;

ALTER TABLE productive_episodes
    DROP CONSTRAINT productive_episodes_credit_source_check,
    ADD CONSTRAINT productive_episodes_credit_source_check
        CHECK (credit_source IN ('client', 'server', 'hackatime'));
