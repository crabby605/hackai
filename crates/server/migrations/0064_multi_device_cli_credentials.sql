ALTER TABLE cli_pairings
    ADD COLUMN device_name TEXT NOT NULL DEFAULT 'HackAI CLI';

ALTER TABLE api_keys
    ADD COLUMN device_name TEXT NOT NULL DEFAULT 'HackAI API key',
    ADD COLUMN last_used_at TIMESTAMPTZ;

CREATE TABLE api_key_upload_keys (
    token_hash BYTEA NOT NULL REFERENCES api_keys(token_hash) ON DELETE CASCADE,
    public_key BYTEA NOT NULL CHECK (octet_length(public_key) = 1952),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (token_hash, public_key)
);

INSERT INTO api_key_upload_keys (token_hash, public_key)
SELECT token_hash, upload_public_key
FROM api_keys
WHERE upload_public_key IS NOT NULL
ON CONFLICT DO NOTHING;
