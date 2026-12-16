-- Admins add reviewers to a whole program. A reviewer still only sees projects
-- whose owner opted in; callers check projects.ysws_review_opt_in.
CREATE TABLE ysws_program_reviewers (
    user_id BIGINT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    program_id BIGINT NOT NULL REFERENCES ysws_programs(id) ON DELETE CASCADE,
    assigned_by BIGINT NOT NULL REFERENCES users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, program_id)
);

CREATE INDEX ysws_program_reviewers_program_idx ON ysws_program_reviewers (program_id, user_id);

-- Every project a reviewer is assigned to, directly or through its program.
CREATE VIEW ysws_reviewer_access AS
SELECT user_id, project_id FROM ysws_project_reviewers
UNION
SELECT r.user_id, p.id FROM ysws_program_reviewers r JOIN projects p ON p.ysws_program_id = r.program_id;
