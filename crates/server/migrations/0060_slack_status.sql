CREATE TABLE IF NOT EXISTS slack_status_oauth_states (
    state_hash BYTEA PRIMARY KEY,
    user_id BIGINT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    expires_at TIMESTAMPTZ NOT NULL
);

CREATE TABLE IF NOT EXISTS slack_status_connections (
    user_id BIGINT PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    slack_user_id TEXT NOT NULL,
    access_token_ciphertext BYTEA NOT NULL,
    access_token_nonce BYTEA NOT NULL,
    last_status_at TIMESTAMPTZ,
    connected_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS slack_status_oauth_states_expiry_idx
    ON slack_status_oauth_states(expires_at);
