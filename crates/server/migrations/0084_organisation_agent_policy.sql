ALTER TABLE organizations
    ADD COLUMN agent_delegations_enabled BOOLEAN DEFAULT TRUE NOT NULL,
    ADD COLUMN agent_policy_revision BIGINT DEFAULT 0 NOT NULL;
