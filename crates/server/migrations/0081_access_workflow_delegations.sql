CREATE TABLE access_workflow_delegations (
    secret_hash BYTEA PRIMARY KEY,
    session_hash BYTEA NOT NULL REFERENCES sessions(token_hash) ON DELETE CASCADE,
    registration BYTEA NOT NULL,
    phase TEXT NOT NULL CHECK (phase IN ('consent', 'code', 'token')),
    callback TEXT,
    challenge TEXT,
    client_state TEXT,
    expires_at TIMESTAMPTZ NOT NULL,
    CHECK (
        (phase = 'consent' AND callback IS NOT NULL AND challenge IS NOT NULL AND client_state IS NOT NULL)
        OR (phase = 'code' AND callback IS NOT NULL AND challenge IS NOT NULL AND client_state IS NULL)
        OR (phase = 'token' AND callback IS NULL AND challenge IS NULL AND client_state IS NULL)
    )
);

CREATE INDEX access_workflow_delegations_session ON access_workflow_delegations (session_hash);
CREATE INDEX access_workflow_delegations_expiry ON access_workflow_delegations (expires_at);
