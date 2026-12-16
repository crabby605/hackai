-- The CLI identifies a project by its repository or folder name. Remember that
-- name when a project is renamed or merged, so later syncs still find it.
CREATE TABLE project_sync_names (
    owner_id BIGINT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    project_id BIGINT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    PRIMARY KEY (owner_id, name)
);

CREATE INDEX project_sync_names_project_idx ON project_sync_names (project_id);

-- Projects renamed earlier whose repository has not synced again since.
INSERT INTO project_sync_names (owner_id, name, project_id)
SELECT DISTINCT ON (p.owner_id, r.remote_name) p.owner_id, r.remote_name, p.id
FROM projects p JOIN repositories r ON r.project_id = p.id
WHERE p.deleted_at IS NULL AND r.remote_name IS NOT NULL AND r.remote_name <> p.name
  AND NOT EXISTS (SELECT 1 FROM projects o WHERE o.owner_id = p.owner_id AND o.name = r.remote_name)
ORDER BY p.owner_id, r.remote_name, p.id;
