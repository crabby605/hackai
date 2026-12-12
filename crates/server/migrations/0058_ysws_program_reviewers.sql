CREATE TABLE ysws_programs (
    id BIGSERIAL PRIMARY KEY,
    slug TEXT NOT NULL UNIQUE CHECK (char_length(slug) BETWEEN 1 AND 64),
    name TEXT NOT NULL CHECK (char_length(name) BETWEEN 1 AND 120),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

ALTER TABLE projects
    ADD COLUMN ysws_program_id BIGINT REFERENCES ysws_programs(id) ON DELETE SET NULL;

ALTER TABLE projects
    ADD COLUMN ysws_review_opt_in BOOLEAN NOT NULL DEFAULT FALSE;

CREATE INDEX projects_ysws_program_idx ON projects (ysws_program_id) WHERE ysws_program_id IS NOT NULL;

-- Membership in this table is the reviewer role. It grants access to this
-- project only; it does not grant account-wide or admin access.
CREATE TABLE ysws_project_reviewers (
    user_id BIGINT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    project_id BIGINT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    assigned_by BIGINT NOT NULL REFERENCES users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, project_id)
);

CREATE INDEX ysws_project_reviewers_project_idx ON ysws_project_reviewers (project_id, user_id);

CREATE TABLE ysws_review_access_log (
    id BIGSERIAL PRIMARY KEY,
    reviewer_user_id BIGINT NOT NULL REFERENCES users(id),
    program_id BIGINT NOT NULL REFERENCES ysws_programs(id),
    project_id BIGINT REFERENCES projects(id),
    subject_user_id BIGINT NOT NULL REFERENCES users(id),
    ip_address INET,
    user_agent TEXT,
    accessed_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX ysws_review_access_log_program_idx ON ysws_review_access_log (program_id, accessed_at DESC);
