UPDATE review_cases SET status = 'closed', updated_at = now() WHERE dedupe_key IN (
    SELECT 'pre-init-episode:' || id FROM productive_episodes WHERE credit_source = 'hackatime'
);
DELETE FROM productive_episodes WHERE credit_source = 'hackatime';
ALTER TABLE productive_episodes
    DROP CONSTRAINT productive_episodes_credit_source_check,
    ADD CONSTRAINT productive_episodes_credit_source_check
        CHECK (credit_source IN ('client', 'server'));
ALTER TABLE projects
    DROP COLUMN hackatime_status,
    DROP COLUMN hackatime_checked_at;
DROP TABLE hackatime_blocks;
