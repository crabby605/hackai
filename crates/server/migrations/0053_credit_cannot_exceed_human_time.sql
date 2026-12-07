-- Enforce the accounting rule at the storage boundary as well as in sync
-- validation: estimated agent runtime can never be credited.
ALTER TABLE productive_episodes
    ADD CONSTRAINT productive_episodes_credit_within_human_time
    CHECK (credited_seconds <= human_edit_seconds);

ALTER TABLE rollups
    ADD CONSTRAINT rollups_credit_within_human_time
    CHECK (credited_seconds <= human_seconds);
