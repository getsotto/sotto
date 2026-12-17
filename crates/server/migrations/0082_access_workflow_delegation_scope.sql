ALTER TABLE access_workflow_delegations
    ADD COLUMN scope TEXT NOT NULL DEFAULT 'workflow:read'
    CHECK (scope IN ('workflow:read', 'workflow:act'));
