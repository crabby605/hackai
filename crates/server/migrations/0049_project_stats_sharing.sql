ALTER TABLE projects ADD COLUMN stats_shared BOOLEAN;
UPDATE projects SET stats_shared = TRUE WHERE private = FALSE;
