-- Device upload keys now use post-quantum ML-DSA-65 public keys.
-- Existing Ed25519 enrollment cannot satisfy the new protocol and must pair again.
ALTER TABLE cli_pairings
    DROP CONSTRAINT IF EXISTS cli_pairings_upload_public_key_check;
ALTER TABLE api_keys
    DROP CONSTRAINT IF EXISTS api_keys_upload_public_key_check;

UPDATE cli_pairings SET upload_public_key = NULL
WHERE upload_public_key IS NOT NULL AND octet_length(upload_public_key) <> 1952;
UPDATE api_keys SET upload_public_key = NULL
WHERE upload_public_key IS NOT NULL AND octet_length(upload_public_key) <> 1952;

ALTER TABLE cli_pairings
    ADD CONSTRAINT cli_pairings_upload_public_key_check
    CHECK (upload_public_key IS NULL OR octet_length(upload_public_key) = 1952);
ALTER TABLE api_keys
    ADD CONSTRAINT api_keys_upload_public_key_check
    CHECK (upload_public_key IS NULL OR octet_length(upload_public_key) = 1952);
