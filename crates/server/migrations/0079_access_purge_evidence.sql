-- The completed deletion transaction writes one receipt per prior registration. There are no
-- foreign keys so receipts can also be restored when an older dump predates the organisation.
CREATE TABLE access_purge_evidence (
    org_id TEXT NOT NULL,
    registration BYTEA NOT NULL CHECK (octet_length(registration) = 32),
    completed_at TIMESTAMPTZ NOT NULL,
    PRIMARY KEY (org_id, registration)
);

INSERT INTO access_purge_evidence (org_id, registration, completed_at)
SELECT l.org_id, l.registration, d.completed_at
FROM access_prior_links l
JOIN organizations o ON o.id = l.org_id AND o.lifecycle_state = 'deleted'
JOIN organization_deletions d ON d.org_id = o.id AND d.state = 'completed'
ON CONFLICT (org_id, registration) DO NOTHING;

-- Existing tombstones need the same credential cleanup as newly completed purges.
DELETE FROM access_org_connections c
USING organizations o
WHERE c.org_id = o.id AND o.lifecycle_state = 'deleted';

DELETE FROM access_connection_attempts a
USING organizations o
WHERE a.org_id = o.id AND o.lifecycle_state = 'deleted';
