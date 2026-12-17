# Release assurance and independent review

**Decision on 17 December 2026 — readiness remains unproven.** This is the
investigation for [#296](https://github.com/getsotto/sotto/issues/296).
The [publication inventory](publication-paths.md) traces the paths at
[`fb4e5c09`](https://github.com/getsotto/sotto/tree/fb4e5c09a6513109eabda497d2767eab259214df).
No v1.0 candidate, publication approval or external audit is implied.

## What is enforced today

Read-only GitHub observations at that revision follow. Repeat these queries
before relying on the results. Repository settings can change independently
of a commit.

```sh
repo=getsotto/sotto
gh api "repos/$repo/rulesets?includes_parents=true"
gh api "repos/$repo/rulesets/18179484"
gh api "repos/$repo/rules/branches/main"
gh api "repos/$repo/environments" --jq '.environments[] | [.name, [.protection_rules[].type], .deployment_branch_policy]'
gh api "repos/$repo/actions/permissions/artifact-and-log-retention"
gh api "repos/$repo/actions/runs?head_sha=fb4e5c09a6513109eabda497d2767eab259214df" --jq '.workflow_runs[] | [.name,.id,.run_attempt,.event,.conclusion]'
gh run list -R "$repo" --workflow release.yml --branch v0.14.0 --limit 1
gh run list -R "$repo" --workflow images.yml --branch v0.14.0 --limit 1
gh run list -R "$repo" --workflow core-fuzz.yml --event schedule --limit 1
```

- The returned active ruleset [sotto protect](https://github.com/getsotto/sotto/rules/18179484)
  targets `main`. It requires an up-to-date PR, resolved threads and six
  GitHub Actions checks (app 15368). The minimum approving review count
  was zero. The four completion checks and two additional checks are
  described in [assurance](assurance.md). No tag ruleset appeared in the
  listing. A separate tag-rules lookup returned 404, so effective tag
  permissions and external organisation controls remain unverified.
- Five environments were visible. Pages and the Stripe coverage sandbox
  showed branch policies. None showed a required reviewer rule. Neither
  [CLI](../.github/workflows/release.yml) nor [image](../.github/workflows/images.yml)
  publication names a release environment. External registry permissions,
  private reporting systems and operator access still need owner confirmation.
- The repository reported a 90-day Actions artefact and log default. Specific
  uploads expire sooner, including 14 days for [Kani](../.github/workflows/kani.yml),
  [coverage](../.github/workflows/coverage.yml) and [codec campaigns](../.github/workflows/core-fuzz.yml).
  Archive authenticated evidence and digests before expiry in restricted,
  immutable storage for the supported lifetime of the release.
- The successful v0.14.0 [CLI](https://github.com/getsotto/sotto/actions/runs/49824139428)
  and [images](https://github.com/getsotto/sotto/actions/runs/49824139470)
  runs shared source `a59d04cabc0be2405f84492eb435f2e62c22f6bf`.
  These are examples of separate runs, not proof of a shared gate.
  At inspection, attempt 1 of [CI](https://github.com/getsotto/sotto/actions/runs/50135326157),
  [Kani](https://github.com/getsotto/sotto/actions/runs/50135325725),
  [coverage](https://github.com/getsotto/sotto/actions/runs/50135326113)
  and [codec](https://github.com/getsotto/sotto/actions/runs/50135326090)
  for `fb4e5c09` were queued or running. The successful [scheduled campaign](https://github.com/getsotto/sotto/actions/runs/50011183389)
  used `52734b31a8cc806ed1dbac3d1ed07525fa144fce`. It cannot satisfy
  the nightly requirement for either of the other commits.

## Proposed publication policy

Resolve the release tag through any annotated tags to a full commit C.
Require it to be the approved candidate on protected main history. Pin the
repository ID, Actions app, trusted controller revision, approved workflow
and validator digests, [manifest](assurance-checks.json) digest, toolchain,
lockfiles and build inputs in a signed decision record. A PR head H, its
synthetic merge M and the eventual merged commit C can all differ. Require
both the run source and the actual tested checkout to equal C. Never infer
the second value from the first or reuse H or M just because a PR merged.

| Evidence | Required source and reuse | Hold publication when |
| --- | --- | --- |
| PR-equivalent checks | All required leaves and completion jobs in `ci`, `kani`, `coverage` and `codec`, including funnel and supply-chain. Use complete latest attempts for C under the approved configuration, at most 24 hours old. | Any job or completion is absent, duplicated, unexpected, incomplete, skipped, neutral, failed, cancelled or timed out. Only inactive profile jobs may be skipped. |
| Full nightly codec profile | Distinct `codec-nightly` run on C under the same policy within 24 hours. Collect both targets, corpus and campaign records. Dispatch the full profile if the scheduled SHA differs. | A short PR campaign substitutes for nightly, campaign records are missing, or a required conclusion is inconclusive. |
| Confirmed critical findings | Authoritative private register covering the candidate and affected components. Snapshot no older than 15 minutes, rechecked immediately before each external write. | Any applicable open critical finding, stale snapshot, unavailable service or ambiguous applicability. A green rerun cannot clear a hold. |
| Distribution | One immutable build per candidate and platform with authenticated source and artefact digests. Verify again at promotion. | Any tag, configuration, build, archive or manifest digest changes, or the approved evidence expires. |

The proposed offline rehearsal (see [assurance checks](assurance.md))
tests the supplied fields for the first three rows. Its example time limits
are proposals. Authentication, provenance and live hold checks remain open.
The separate [macOS monitor](../.github/workflows/macos.yml) is outside the
manifest. Include its results and [agent rehearsals](../.github/workflows/agent-rehearsal.yml)
in the audit package. A confirmed critical finding from any source blocks release.

## Implementation order and acceptance tests

1. **Approve the trust boundary.** Release owners and the security lead agree
   scope, clocks, retention and roles. Protect tags and publisher identities.
   Run the controller from a separately reviewed revision with read-only
   collectors. Candidate jobs must never receive publishing credentials.
   Demonstrate that an unapproved workflow revision and an untrusted evidence
   file cannot produce a publishing capability.
2. **Collect evidence.** Fetch the latest run attempt and every page of its
   jobs from the expected repository and verify checkout attestations.
   Bind the complete evidence set to C and its configuration. CI currently
   has no manual trigger. Add a controlled exact-commit execution path before
   depending on fresh reruns. Test a new attempt superseding a pass, incomplete
   pagination, different tested SHA, absent artefacts and unavailable APIs.
   Every case must stop promotion until a complete new decision is recorded.
3. **Establish durable holds.** Designated security triagers record confirmed
   critical findings in an append-only private ledger. Require a separate
   security approver to sign clearance referencing the fix commit, affected
   versions, retest evidence, reviewer and timestamp. Record every transition
   with a monotonic revision. Preserve prior entries. Export only an opaque
   decision ID, revision and verdict. Reject a stale revision, self-clearance
   or a later successful campaign with a still-open hold.
4. **Serialise promotion.** Acquire a durable lease per release and a separate
   registry lock for shared aliases. Bind each write to the current lease,
   hold revision, tag resolution and signed decision. Upload builds privately
   until approved, including per-architecture images. Gate manual GHCR
   candidates as external writes too. Ordinary host deployments should consume
   approved immutable digests. Keep the independent status site outside this
   product gate. Test two publishers racing, a tag move, a hold opened between
   writes and a crash after one upload. Reconcile already published digests
   before resuming under a fresh decision. Stop on mismatch, retain partial
   publication evidence and never silently replace a released tag. Move
   `latest` last and never move it backwards on a delayed retry.
5. **Rehearse and review.** Use disposable destinations, verify signatures and
   installation on each platform, inspect both image architectures, and
   require owner approval of the dry-run record before enabling enforcement.
   Keep [#296](https://github.com/getsotto/sotto/issues/296) open for reviewed
   decisions and linked enforcement work.
