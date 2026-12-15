-- Assign each grant row a generation and keep its last issued revision after cancellation.
ALTER TABLE environment_grants
    ADD COLUMN grant_generation BIGINT GENERATED ALWAYS AS IDENTITY,
    ADD COLUMN last_deadline_revision BIGINT NOT NULL DEFAULT -1
        CHECK (last_deadline_revision >= -1);

ALTER TABLE environment_grants
    ADD CONSTRAINT environment_grants_generation_unique UNIQUE (grant_generation);

-- Keep obligations independently of grant rows. The rotation transaction will explicitly
-- confirm removal or carry a retained recipient's obligation forward.
CREATE TABLE assisted_grant_deadlines (
    grant_generation BIGINT PRIMARY KEY,
    env_id TEXT NOT NULL REFERENCES environments (id) ON DELETE CASCADE,
    user_id TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    deadline_at TIMESTAMPTZ NOT NULL,
    deadline_revision BIGINT NOT NULL DEFAULT 0 CHECK (deadline_revision >= 0),
    removal_confirmed_at TIMESTAMPTZ
);

CREATE INDEX assisted_grant_deadlines_environment_idx
    ON assisted_grant_deadlines (env_id, deadline_at)
    WHERE removal_confirmed_at IS NULL;

CREATE INDEX assisted_grant_deadlines_recipient_history_idx
    ON assisted_grant_deadlines (env_id, user_id, grant_generation DESC);
