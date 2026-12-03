CREATE TABLE user_fraud_reviews (
    user_id BIGINT PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    admin_user_id BIGINT NOT NULL REFERENCES users(id),
    decision TEXT NOT NULL CHECK (decision IN ('confirmed_fraud', 'not_fraud', 'insufficient_evidence')),
    decided_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
