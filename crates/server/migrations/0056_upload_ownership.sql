ALTER TABLE cli_pairings
    ADD COLUMN IF NOT EXISTS upload_public_key BYTEA
    CHECK (upload_public_key IS NULL OR octet_length(upload_public_key) = 32);
ALTER TABLE api_keys
    ADD COLUMN IF NOT EXISTS upload_public_key BYTEA
    CHECK (upload_public_key IS NULL OR octet_length(upload_public_key) = 32);

CREATE TABLE IF NOT EXISTS upload_claims (
    user_id BIGINT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    batch_id TEXT NOT NULL,
    body_sha256 TEXT NOT NULL CHECK (body_sha256 ~ '^[0-9a-f]{64}$'),
    PRIMARY KEY (user_id, batch_id)
);
