ALTER TABLE productive_episodes ADD COLUMN session_titles TEXT[] NOT NULL DEFAULT '{}';
ALTER TABLE user_feedback ADD COLUMN annotation_events TEXT[] NOT NULL DEFAULT '{}';

CREATE INDEX derived_session_transcript_turns_event_idx
    ON derived_session_transcript_turns (event_id);
