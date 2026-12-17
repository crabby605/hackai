-- Human seconds left out of a session because another session already has them.
ALTER TABLE productive_episodes ADD COLUMN overlap_seconds BIGINT NOT NULL DEFAULT 0;
