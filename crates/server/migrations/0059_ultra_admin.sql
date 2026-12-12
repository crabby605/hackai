ALTER TABLE users
    ADD COLUMN is_ultra_admin BOOLEAN NOT NULL DEFAULT FALSE;

-- The named owner account is the bootstrap super-admin. All subsequent
-- promotions and removals are controlled by this role through the API.
UPDATE users
SET is_admin = TRUE, is_ultra_admin = TRUE
WHERE username = 'crabby605';

CREATE INDEX users_ultra_admin_idx ON users (is_ultra_admin) WHERE is_ultra_admin = TRUE;
