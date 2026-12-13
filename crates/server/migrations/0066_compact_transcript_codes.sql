-- Keep the fixed transcript vocabularies compact on disk as well as on the
-- wire. API handlers decode these values to the existing readable labels.
ALTER TABLE derived_session_transcript_turns
    ALTER COLUMN user_act TYPE SMALLINT USING CASE user_act
        WHEN 'specify' THEN 0
        WHEN 'nudge' THEN 1
        WHEN 'report_failure' THEN 2
        WHEN 'steer' THEN 3
        WHEN 'decide' THEN 4
        WHEN 'approve' THEN 5
        WHEN 'reject_or_revert' THEN 6
        WHEN 'interrupt' THEN 7
        WHEN 'ask_to_understand' THEN 8
        WHEN 'meta' THEN 9
        WHEN 'prompt' THEN 10
    END::SMALLINT;

ALTER TABLE derived_session_transcript_turns
    ALTER COLUMN new_information TYPE SMALLINT USING CASE new_information
        WHEN 'none' THEN 0
        WHEN 'low' THEN 1
        WHEN 'medium' THEN 2
        WHEN 'high' THEN 3
    END::SMALLINT;

ALTER TABLE derived_session_transcript_turns
    ALTER COLUMN agent_state TYPE SMALLINT USING CASE agent_state
        WHEN 'awaiting_response' THEN 0
        WHEN 'asked' THEN 1
        WHEN 'planned' THEN 2
        WHEN 'explained' THEN 3
        WHEN 'edited_green' THEN 4
        WHEN 'edited_red' THEN 5
        WHEN 'edited_unverified' THEN 6
        WHEN 'claimed_done_unverified' THEN 7
        WHEN 'tool_error' THEN 8
        WHEN 'blocked' THEN 9
        WHEN 'looping' THEN 10
    END::SMALLINT;

ALTER TABLE derived_session_transcript_turns
    ALTER COLUMN verification TYPE SMALLINT USING CASE verification
        WHEN 'green' THEN 0
        WHEN 'red' THEN 1
        WHEN 'unverified' THEN 2
        WHEN 'not_applicable' THEN 3
        WHEN 'none' THEN 3
    END::SMALLINT;

ALTER TABLE derived_session_transcript_turns
    ADD CONSTRAINT derived_turn_user_act_code_check CHECK (user_act BETWEEN 0 AND 10),
    ADD CONSTRAINT derived_turn_new_information_code_check CHECK (new_information BETWEEN 0 AND 3),
    ADD CONSTRAINT derived_turn_agent_state_code_check CHECK (agent_state BETWEEN 0 AND 10),
    ADD CONSTRAINT derived_turn_verification_code_check CHECK (verification BETWEEN 0 AND 3);
