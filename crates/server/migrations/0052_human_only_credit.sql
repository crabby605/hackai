-- Credit only human activity. Agent runtime remains a separate estimate.
UPDATE productive_episodes
SET credited_seconds = LEAST(credited_seconds, human_edit_seconds)
WHERE credited_seconds > human_edit_seconds;

UPDATE rollups
SET credited_seconds = LEAST(credited_seconds, human_seconds)
WHERE credited_seconds > human_seconds;
