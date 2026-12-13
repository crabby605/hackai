-- Migration 0004 created a smaller audit table before 0027 attempted to
-- create the expanded schema with CREATE TABLE IF NOT EXISTS. Add the fields
-- used by current admin audit writes even when that older table already exists.
ALTER TABLE admin_audit_log
    ADD COLUMN IF NOT EXISTS details JSONB,
    ADD COLUMN IF NOT EXISTS ip_address INET,
    ADD COLUMN IF NOT EXISTS user_agent TEXT;

ALTER TABLE admin_audit_log
    ALTER COLUMN admin_user_id DROP NOT NULL;
