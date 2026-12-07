-- Preview by default. Set apply=true only after reviewing the rollback run.
\set ON_ERROR_STOP on
\if :{?apply}
\else
  \set apply false
\endif
BEGIN;
SET LOCAL lock_timeout = '3s';
SET LOCAL statement_timeout = '20s';

CREATE TEMP TABLE qa_users ON COMMIT DROP AS
SELECT id FROM users
WHERE (id, username, auth_subject) IN (
    (44, 'test-builder', 'test-synthetic-builder-subject'),
    (45, 'test-recovery', 'test-synthetic-recovery-subject'),
    (46, 'test-fraud-cadence', 'test-synthetic-fraud-cadence-subject'),
    (47, 'test-fraud-overlap', 'test-synthetic-fraud-overlap-subject')
);

CREATE TEMP TABLE qa_projects ON COMMIT DROP AS
SELECT p.id FROM projects p JOIN users u ON u.id = p.owner_id
WHERE (p.id, p.owner_id) IN ((6,44),(7,45),(8,46),(9,47))
  AND p.name = 'TEST · Synthetic QA workspace' AND p.owner_id IN (SELECT id FROM qa_users)
   OR (p.id = 19 AND p.name = 'TEST · Personal dashboard demo' AND u.username = 'crabby605');

DO $$
BEGIN
    IF current_database() <> 'hackai' OR
        (SELECT COUNT(*) FROM qa_users) <> 4 OR
        (SELECT COUNT(*) FROM qa_projects) <> 5 THEN
        RAISE EXCEPTION 'Production QA fixture set did not match the reviewed inventory';
    END IF;
    IF EXISTS (SELECT 1 FROM productive_episodes
        WHERE project_id IN (SELECT id FROM qa_projects) AND session_key NOT LIKE 'test-%') THEN
        RAISE EXCEPTION 'An identified test project now contains real sessions';
    END IF;
    IF EXISTS (SELECT 1 FROM projects
        WHERE owner_id IN (SELECT id FROM qa_users) AND id NOT IN (SELECT id FROM qa_projects)) THEN
        RAISE EXCEPTION 'An identified QA account now owns additional projects';
    END IF;
END $$;

DELETE FROM user_feedback WHERE project_id IN (SELECT id FROM qa_projects);
DELETE FROM prompt_events WHERE project_id IN (SELECT id FROM qa_projects);
DELETE FROM productive_episodes WHERE project_id IN (SELECT id FROM qa_projects);
DELETE FROM projects WHERE id IN (SELECT id FROM qa_projects) RETURNING id, name;
DELETE FROM users WHERE id IN (SELECT id FROM qa_users) RETURNING id, username;

\if :apply
    COMMIT;
\else
    ROLLBACK;
\endif
