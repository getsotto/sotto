SELECT json_build_object(
    'format_version', 3,
    'resource_kind', 'access_organisation_purge',
    'org_id', org_id,
    'registration', encode(registration, 'hex'),
    'completed_at', completed_at
)::text
FROM access_purge_evidence
ORDER BY org_id, registration;
