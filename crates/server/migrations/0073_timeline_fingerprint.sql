-- Finds sessions whose event timeline was copied from another one.
CREATE INDEX productive_episodes_timeline_idx
    ON productive_episodes (md5(credit_timeline::TEXT))
    WHERE jsonb_array_length(credit_timeline) >= 10;
