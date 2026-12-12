-- Operator-issued Cloud coverage for internal test accounts.
--
-- These rows sit beside the provider projection instead of inside it. The Stripe collector only
-- accepts its own sources, so an internal source in the projection would stop provider refreshes
-- for that person. Eligibility merges active grants with the projection when it is read.

CREATE TABLE cloud_internal_coverage_grants (
    grant_id      TEXT PRIMARY KEY CHECK (grant_id ~ '^[A-Za-z0-9_-]{1,128}$'),
    -- Deliberately not a foreign key. Rows outlive account deletion so a grant_id is never
    -- reissued, and a delayed retry or revocation cannot reach a different account. The grant
    -- endpoint checks and locks the account row when it creates a grant.
    beneficiary_id TEXT NOT NULL,
    starts_at     TIMESTAMPTZ NOT NULL,
    ends_at       TIMESTAMPTZ NOT NULL,
    duration_days INTEGER NOT NULL CHECK (duration_days BETWEEN 1 AND 90),
    reason        TEXT NOT NULL CHECK (btrim(reason) <> '' AND length(reason) <= 500),
    granted_by    TEXT NOT NULL CHECK (btrim(granted_by) <> '' AND length(granted_by) <= 80),
    revoked_at    TIMESTAMPTZ,
    revoked_by    TEXT CHECK (revoked_by IS NULL OR (btrim(revoked_by) <> '' AND length(revoked_by) <= 80)),
    revoke_reason TEXT CHECK (revoke_reason IS NULL OR (btrim(revoke_reason) <> '' AND length(revoke_reason) <= 500)),
    created_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    -- Whole hours rather than calendar days, so the length does not depend on the session time zone.
    CHECK (ends_at = starts_at + make_interval(hours => duration_days * 24)),
    CHECK (
        (revoked_at IS NULL AND revoked_by IS NULL AND revoke_reason IS NULL)
        OR (revoked_at IS NOT NULL AND revoked_by IS NOT NULL AND revoke_reason IS NOT NULL
            AND revoked_at >= starts_at)
    )
);

CREATE INDEX cloud_internal_coverage_grants_beneficiary_idx
    ON cloud_internal_coverage_grants (beneficiary_id, starts_at);
