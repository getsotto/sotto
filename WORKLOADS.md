# GitHub Actions workload identities

A trusted host can verify a GitHub Actions job before accepting work from it. The job
requests a short-lived OpenID Connect (OIDC) token for that host. Verification returns
run metadata only. It never unlocks the vault or issues a machine token.

## Set the trust policy on the host

Choose a protected branch and a workflow whose changes require review. The verifier identifies
a workflow, so every job with `id-token: write` in that workflow can obtain the same
audience. Trust every step in every such job. Use a separate workflow if any sibling
job with that permission runs untrusted code.
Keep the verifier, its arguments and its data directory under the host operator's control.
Never derive policy from the job's request.

Run inside a trusted project containing `sotto.toml`, or one of its subdirectories.
Use `sotto init` to initialise a new project if needed. Keep the host's Sotto data
directory outside the checkout, including any `SOTTO_DATA_DIR` override. The host
must be able to write its local replay records there.

Pipe a fresh token to the following command and close standard input. Replace the
sample IDs, workflow ref and audience with your own values.

```sh
sotto workload verify \
  --owner-id 23 --repository-id 42 \
  --workflow-ref owner/repo/.github/workflows/eval.yml@refs/heads/main \
  --audience sotto:ci:evaluation
```

The host reads up to 16 KiB plus a line ending. Use a confidential transport and keep
tokens out of logs, command arguments, workflow outputs and artefacts. On success, check
the exit status and consume the JSON directly from the trusted process. For example,

```json
{"repository_id":42,"owner_id":23,"workflow_ref":"owner/repo/.github/workflows/eval.yml@refs/heads/main","run_id":123,"run_attempt":1,"expires_at":1900000300}
```

The expiry is in Unix seconds. This output is a local decision, with no signature of its
own. Never accept a copy supplied by a caller as proof of identity.

## Request an identity

Use the [GitHub Actions OIDC reference](https://docs.github.com/en/actions/reference/security/oidc)
to grant the trusted job `id-token: write` and call the Actions toolkit's
`core.getIDToken('sotto:ci:evaluation')` inside that job. Use a unique audience for each
relying service and deployment, beginning with `sotto:ci:`. Send each token once.

## What the verifier checks

The host retrieves public keys from GitHub's fixed HTTPS signing-key endpoint without
following redirects. It checks RS256 signatures, issuer, exact audience, owner and
repository IDs, workflow path, branch and push event. Tags, pull requests and calls
through a different reusable workflow are excluded. Protect the branch separately.
A workflow ref follows changes on that branch.

Tokens must already be valid, unexpired and issued for at most ten minutes. Keep the
host clock synchronised. A long-running verifier caches public keys for up to one minute.
A new signing key can take that long to be accepted.

All processes sharing the same Sotto data directory use a dedicated replay database. The host
records a digest of the token ID and its expiry. It remembers the latest expiry removed
during cleanup. If the clock moves back before that time, verification stops until
the clock catches up. A new token from
the same job is a new identity assertion. The check does not impose a job budget.
Independent hosts or restoring an older database can permit reuse. Keep a single
authoritative store and wait for outstanding tokens to expire after restoring it.
