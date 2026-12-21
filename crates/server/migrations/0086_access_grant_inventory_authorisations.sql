CREATE TABLE access_grant_inventory_authorisations (
    token_hash BYTEA PRIMARY KEY CHECK (octet_length(token_hash) = 32),
    owner_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    campaign_id UUID NOT NULL,
    consent_id UUID NOT NULL REFERENCES access_grant_inventory_consents(consent_id) ON DELETE CASCADE,
    expires_at TIMESTAMPTZ NOT NULL
);

CREATE INDEX access_grant_inventory_authorisations_expiration
    ON access_grant_inventory_authorisations (expires_at);
CREATE INDEX access_grant_inventory_authorisations_consent
    ON access_grant_inventory_authorisations (consent_id);

ALTER TABLE access_grant_inventory_snapshots
    ADD COLUMN authorisation_hash BYTEA
    REFERENCES access_grant_inventory_authorisations(token_hash) ON DELETE CASCADE;

CREATE INDEX access_grant_inventory_snapshots_authorisation
    ON access_grant_inventory_snapshots (authorisation_hash) WHERE authorisation_hash IS NOT NULL;
