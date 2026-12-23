# Assurance checks

The repository's assurance checks run from four workflows: the normal CI matrix, Kani,
native coverage and codec fuzzing. Each workflow ends with a completion job that reads the
jobs from its own GitHub Actions run and checks the versioned list in
`.ci/assurance-checks.json`. A completion job is successful only when every expected leaf
job for that event and run attempt concluded `success`.

The completion job does not search for an older check with the same name. It binds the
verdict to the current run ID, attempt and workflow path, and compares the API's PR head SHA
with the event's expected source SHA while recording the checked-out SHA separately. A pull
request can legitimately have different values because Actions tests its synthetic merge ref.
Missing, skipped,
neutral, cancelled, timed-out, duplicated or unexpected jobs fail the completion check.
The codec workflow selects the PR or nightly group from the event; the skipped profile is
not part of that invocation's expected set.

The CI group covers Linux and Windows only. Hosted macOS runners are often short of capacity,
and a macOS job that never got a runner failed the gate for changes whose tests had passed. The
macOS jobs therefore run after merge in `.github/workflows/macos.yml`, on pushes to `main`,
nightly and on manual dispatch. That workflow is not a required check. When a macOS job runs and
fails, it opens or updates an issue labelled `macos-alert`, and a later fully passing run closes
it. A job that GitHub cancelled before any runner picked it up opens no issue.

The `sotto protect` ruleset requires the four completion contexts in addition to its existing
funnel and supply-chain requirements. The live ruleset is the authority for enforcement; this
document describes the contract those contexts implement.

These completion jobs run in the ordinary pull request workflows and use the reviewed workflow
revision. They enforce accidental omissions, skips and incomplete runs. They do not provide
hostile-contributor isolation from a change that rewrites the workflow, manifest or validator;
a future trusted default-branch workflow would be required for that threat model.

## Local validator fixtures

The validator can inspect a captured run without making a GitHub API request:

```sh
scripts/check-assurance --group kani --jobs-file /path/to/run.json \
  --expected-sha "$GIT_COMMIT"
```

The fixture contains `run` with `id`, `status`, `run_attempt`, `head_sha` and
`workflow_path`, plus a `jobs` array containing each job's `name` and `conclusion`.
For a live completion job, the workflow supplies `GITHUB_TOKEN`, `GITHUB_REPOSITORY`,
`GITHUB_RUN_ID`, `GITHUB_RUN_ATTEMPT` and `GITHUB_SHA` automatically.

## Interpreting results

The completion check validates execution identity and conclusions. It does not replace the
leaf job's own evidence. Kani remains bounded formal verification; coverage identifies
tested paths without a threshold; fuzzing records its seed, corpus and campaign evidence.
Nightly campaigns are longer and are not PR requirements. A campaign finding or incomplete
nightly result is triaged separately and does not automatically clear a release hold.

Run the validator tests with:

```sh
python3 -B -m unittest scripts/tests/test_assurance.py -v
```

## Rehearse a release evidence decision

[Issue #296](https://github.com/getsotto/sotto/issues/296) asks how to prevent
publication on incomplete evidence. The offline checker models the decision.
It never requests credentials, contacts GitHub, signs a build or publishes a
release. Run it from a reviewed checkout with its own scripts and manifest.
Use an independently selected, fully resolved release commit as the expected SHA.

```sh
candidate=$(git rev-parse --verify 'HEAD^{commit}')
scripts/check-release-assurance --expected-sha "$candidate" --evidence /path/to/evidence.json
python3 -B -m unittest scripts/tests/test_release_assurance.py scripts/tests/test_release_manifest.py -v
```

A pass prints `{"status":"passed","commit":"…"}` and exits zero. A refusal
exits non-zero with a fixed reason code. Treat missing output as a refusal.
The test suite builds synthetic evidence and exercises the CLI without a tag.

### Evidence format

Use one UTF-8 JSON object. The field lists below are exhaustive. Timestamps
are UTC to whole seconds, for example `2026-12-17T10:00:00Z`.

| Object | Fields and required values |
| --- | --- |
| Root | Integer `version` 1, `manifest_sha256` (lowercase hexadecimal SHA-256 of the exact [manifest](assurance-checks.json) bytes), `runs` array and `holds` object |
| Each runs entry | `group`, `run` object, `tested_sha` from checkout, `completed_at` within the past 24 hours and `jobs` array |
| Run | Positive integer `id` and `run_attempt`, `head_sha`, `workflow_path` from the manifest, `status` equal to `completed` and `conclusion` equal to `success` |
| Each jobs entry | `name` and `conclusion` for one job from this run attempt |
| Holds | `checked_at` within the past 15 minutes and integer `unresolved_critical` equal to zero |

Supply every manifest group once with a distinct run ID, including separate
`codec` and `codec-nightly` campaigns. Both SHAs must match the expected
40-character lowercase commit. Include every required job and the completion
job exactly once, all successful. Omit inactive profile jobs or mark them
`skipped`. Future timestamps fail. These windows are proposed policy.

The file is an assertion by its producer. The checker cannot authenticate the
source, detect a superseded attempt, inspect private findings or prove that
the tested code produced the distributed bytes. Never use a passing fixture
as publication authority. Keep private details out of the input.

## Authorise publication

Use a reviewed merge commit on `main`. Wait for CI, Kani, coverage and
the short codec campaign on that push. Dispatch **Core codec fuzzing**
on `main` with **nightly** selected while the same commit is at the tip.
A later manual short campaign supersedes the nightly result. All five
campaigns must finish successfully within 24 hours. If a run expires,
rerun the complete workflow on that commit. If a newer short campaign
has superseded the nightly run, dispatch a new nightly while the candidate
is still the tip. Once main has advanced, rerunning the earlier nightly
cannot change the order. Abandon the candidate and prepare a new reviewed
commit with a new patch version and a fresh nightly. Leave existing tags
and public files untouched. Check the release rehearsal
and confirm that the tag resolves to the reviewed SHA.

An administrator must check the private record of critical findings,
including unresolved findings from earlier versions, and review the fix
and retest evidence before clearing the exact commit. Keep finding details
private. Use the full 40-character lower-case SHA as `sha`. Issue clearance
after validation has recorded the eligible administrators and when the
publishing job is ready. An account must be an administrator at the start
of the build and at publication. Cancel pending releases and repeat validation
if repository roles change in between. GitHub does not report historical roles
on individual statuses. This command records a public decision.

```sh
gh api --method POST "repos/getsotto/sotto/statuses/$sha" \
  -f context=sotto/release-clearance -f state=success -f description="clear $sha"
```

To stop further writes for this commit, record a hold and cancel active
publishers. Repeat for each affected candidate.

```sh
gh api --method POST "repos/getsotto/sotto/statuses/$sha" \
  -f context=sotto/release-clearance -f state=failure -f description=hold
```

`scripts/check-publication` reads GitHub directly with the workflow token.
Only the newest matching status counts. Its creator must still be a human
account with repository administrator permission. Clearance expires after
15 minutes. A missing decision, permission change, failed lookup, incomplete
attempt or moved tag blocks publication. Renew only after reviewing the
evidence again. Rerun the failed job with the original build artefacts.
If GitHub release creation stopped during upload, follow the recovery
procedure below before rerunning. Never move a public tag or overwrite
divergent bytes. Use a patch release if published files need to change.

The decision covers one commit across publishers. It relies on administrator
judgement and trusted workflows, including the code checked out at the tag.
Actions run metadata identifies the checkout expected by these workflows.
It cannot prove what a modified workflow actually built. A read immediately
before a command cannot revoke an operation already in flight. Separate
publisher credentials, tag protection, a private findings ledger and
independent review remain part of [#296](release-readiness.md).

## Recover an interrupted upload

1. Stop other publishers. Inspect `gh release view "$tag" --json isDraft,assets,tagName`
   and verify the tag still resolves to the original candidate. A published
   release, unexpected draft or unknown state requires investigation.
2. For an unpublished draft from this run, preserve the draft metadata,
   uploaded files and workflow run ID privately. Compare every uploaded
   archive and inventory with the original build artefacts. Verify available
   signatures against the exact tag and compare the contract with the tagged
   source. Stop on any mismatch or if the original evidence is unavailable.
3. A rerun cannot append safely to an existing draft. Have an administrator
   confirm the release is still a draft and discard only that unpublished
   draft in GitHub, preserving the Git tag. Renew clearance and rerun the
   failed publishing job with its original build artefacts. Verify the
   [published files and image digests](../SECURITY.md#verifying-releases).
4. Keep external registry writers paused during recovery. The image job
   serialises workflow promotions, rechecks tags after clearance and reads
   back the promoted digest. GHCR writes can still race an external writer
   between the last read and the write. Investigate any divergence before
   resuming and keep consumers pinned to the verified digest.

### Compare a draft with its original upload

The release job keeps the signed files in an Actions artefact named
`release-recovery-N` after clearance, where N is the run attempt. This
copy has the repository's Actions visibility and retention. It can be
downloaded before the release is public. Repeated signing produces new
bundles, so use the precise attempt that created the draft.

From a trusted checkout on Linux or macOS, confirm the repository, workflow,
tag, SHA and attempt in Actions. Set `run`, `attempt` and `tag` accordingly.
Use a fresh private directory and stop if any download fails.

```sh
set -eu
work=$(mktemp -d)
gh run download "$run" -R getsotto/sotto -n "release-recovery-$attempt" -D "$work/original"
gh release view "$tag" -R getsotto/sotto --json isDraft,tagName,assets > "$work/draft.json"
mkdir "$work/downloaded"
if jq -e '.assets | length > 0' "$work/draft.json" >/dev/null; then
  gh release download "$tag" -R getsotto/sotto -D "$work/downloaded"
fi
scripts/check-release-draft --tag "$tag" --metadata "$work/draft.json" \
  --original "$work/original" --downloaded "$work/downloaded"
```

The offline check compares every available byte, including signature bundles,
and checks the original payload hashes. A `matching_subset` result lists
missing assets. It does not authenticate the original files or grant
clearance. Verify signatures separately, preserve the evidence and repeat
the draft check immediately before any recovery decision. A blocked result,
expired artefact or changed draft requires investigation.

Run `python3.12 -B -m unittest discover -s scripts/tests -p 'test_release_draft.py'`
and repeat with `test_image_recovery.py` to rehearse interrupted writes offline.
The image rehearsal workflow also retries promotion in a disposable registry
and checks that an older retry leaves a newer `latest` intact.

## Rehearse verification offline

On Linux or macOS, run the following from the repository root.

```sh
python3.12 -B -m unittest discover -s scripts/tests -p 'test_release_rehearsal.py'
```

The rehearsal builds a temporary release with five archives, a workspace
inventory, the Access contract, checksums and fixture bundles. It passes
the verifier's archive hashes to the installation check and runs a disposable
shell executable. It also checks that changed bytes, failed attestations,
rejected image signatures and a moved latest tag block verification.
The command stubs remote clients and signature decisions. Use the
[native release checks](../SECURITY.md#check-installation-on-native-runners)
to verify a real release.
