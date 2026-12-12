ALTER TABLE api_keys
    ADD COLUMN token_ciphertext BYTEA,
    ADD COLUMN token_nonce BYTEA,
    ADD CONSTRAINT api_keys_encrypted_token_pair CHECK (
        (token_ciphertext IS NULL AND token_nonce IS NULL)
        OR (token_ciphertext IS NOT NULL AND token_nonce IS NOT NULL)
    );
