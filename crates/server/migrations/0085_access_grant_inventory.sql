ALTER TABLE environment_grants
    ADD COLUMN inventory_revision BIGINT NOT NULL DEFAULT 1 CHECK (inventory_revision > 0);

-- Retained grants keep their generation when rewrapped. Track the changed grant separately.
CREATE FUNCTION bump_grant_inventory_revision() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF OLD.enc_vault_key IS DISTINCT FROM NEW.enc_vault_key
        OR OLD.last_deadline_revision IS DISTINCT FROM NEW.last_deadline_revision THEN
        NEW.inventory_revision := OLD.inventory_revision + 1;
    END IF;
    RETURN NEW;
END;
$$;

CREATE TRIGGER environment_grants_inventory_revision
    BEFORE UPDATE OF enc_vault_key, last_deadline_revision ON environment_grants
    FOR EACH ROW EXECUTE FUNCTION bump_grant_inventory_revision();

CREATE TABLE access_grant_inventory_consents (
    org_id TEXT NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    environment_id TEXT NOT NULL REFERENCES environments(id) ON DELETE CASCADE,
    consent_id UUID NOT NULL UNIQUE,
    active_attempt_id TEXT NOT NULL REFERENCES access_connection_attempts(id) ON DELETE CASCADE,
    PRIMARY KEY (org_id, environment_id)
);

CREATE TABLE access_grant_inventory_snapshots (
    snapshot_id UUID PRIMARY KEY,
    org_id TEXT NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    environment_id TEXT NOT NULL REFERENCES environments(id) ON DELETE CASCADE,
    actor_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    active_attempt_id TEXT NOT NULL REFERENCES access_connection_attempts(id) ON DELETE CASCADE,
    consent_id UUID NOT NULL REFERENCES access_grant_inventory_consents(consent_id) ON DELETE CASCADE,
    fingerprint BYTEA NOT NULL CHECK (octet_length(fingerprint) = 32),
    expires_at TIMESTAMPTZ NOT NULL
);

CREATE INDEX access_grant_inventory_expiration ON access_grant_inventory_snapshots (expires_at);
