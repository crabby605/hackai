-- The server calculates credited time from an event timeline (event times and
-- types only). Time from CLIs that send no timeline stays 'client'.
CREATE TABLE credit_proofs (
    id BIGSERIAL PRIMARY KEY,
    user_id BIGINT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    batch_id TEXT NOT NULL,
    -- SHA-256 of each session statement covered by this proof.
    leaves JSONB NOT NULL,
    -- KMS signature over the leaves; NULL until the signer answers.
    receipt JSONB,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (user_id, batch_id)
);

ALTER TABLE productive_episodes
    ADD COLUMN credit_source TEXT NOT NULL DEFAULT 'client'
        CHECK (credit_source IN ('client', 'server')),
    ADD COLUMN credit_timeline JSONB,
    ADD COLUMN credit_proof_id BIGINT REFERENCES credit_proofs(id) ON DELETE SET NULL;

CREATE INDEX productive_episodes_credit_proof_idx ON productive_episodes (credit_proof_id);
