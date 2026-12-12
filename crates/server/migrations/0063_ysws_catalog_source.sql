ALTER TABLE ysws_programs
    ADD COLUMN source_id TEXT;

ALTER TABLE ysws_programs
    ADD COLUMN is_listed BOOLEAN NOT NULL DEFAULT TRUE;

CREATE UNIQUE INDEX ysws_programs_source_id_unique
    ON ysws_programs (source_id)
    WHERE source_id IS NOT NULL;

CREATE TABLE ysws_program_catalog_sync (
    id SMALLINT PRIMARY KEY CHECK (id = 1),
    synced_at TIMESTAMPTZ NOT NULL
);
