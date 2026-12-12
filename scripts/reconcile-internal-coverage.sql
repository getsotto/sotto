-- Run offline in a single transaction after loading one final API receipt per grant
-- into pg_temp.internal_coverage_receipts (receipt jsonb NOT NULL). See deploy/README.md.
-- The operator's independent record must cover the entire restored inventory, including
-- ended grants. Never issue new coverage or replace a revocation during recovery.
DO $replay$
BEGIN
    LOCK TABLE cloud_internal_coverage_grants IN SHARE ROW EXCLUSIVE MODE;

    IF EXISTS (
        SELECT 1 FROM pg_temp.internal_coverage_receipts
        GROUP BY receipt->>'grant_id' HAVING count(*) > 1
    ) THEN
        RAISE EXCEPTION 'duplicate internal coverage receipt';
    END IF;

    -- Reapply only missing revocations. Receipts carry whole epoch seconds. For a grant
    -- revoked in its first second, preserve the lower bound imposed by the schema.
    UPDATE cloud_internal_coverage_grants g
    SET revoked_at = greatest(g.starts_at, to_timestamp((r.receipt->>'revoked_at')::bigint)),
        revoked_by = r.receipt->>'revoked_by',
        revoke_reason = r.receipt->>'revoke_reason'
    FROM pg_temp.internal_coverage_receipts r
    WHERE g.grant_id = r.receipt->>'grant_id'
      AND g.revoked_at IS NULL AND r.receipt->>'revoked_at' IS NOT NULL;

    -- Compare the entire resulting inventory at the precision of the API. Any mismatch
    -- rolls back the update above, including a conflicting identity or original cutoff.
    IF EXISTS (
        SELECT 1 FROM cloud_internal_coverage_grants g
        FULL JOIN pg_temp.internal_coverage_receipts r ON g.grant_id = r.receipt->>'grant_id'
        WHERE g.grant_id IS NULL OR r.receipt IS NULL OR g.revoked_at > clock_timestamp()
           OR r.receipt IS DISTINCT FROM jsonb_build_object(
               'grant_id', g.grant_id, 'beneficiary_id', g.beneficiary_id,
               'starts_at', floor(extract(epoch FROM g.starts_at))::bigint,
               'ends_at', floor(extract(epoch FROM g.ends_at))::bigint,
               'duration_days', g.duration_days, 'reason', g.reason, 'granted_by', g.granted_by,
               'revoked_at', floor(extract(epoch FROM g.revoked_at))::bigint,
               'revoked_by', g.revoked_by, 'revoke_reason', g.revoke_reason)
    ) THEN
        RAISE EXCEPTION 'missing or inconsistent internal coverage receipt';
    END IF;
END
$replay$;
