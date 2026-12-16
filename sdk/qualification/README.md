# Staging qualification

Use a disposable organisation on the staging Access issuer. Keep Access checks
and the paid provider smoke as separate activities. The smoke makes one
synthetic model request and can incur a charge. Its success means the broker
returned a valid text reply. The script discards that reply without inspecting
its contents.

## Access read, action and revocation

- Confirm the staging issuer, exact organisation ID, disposable project and
  environment ID on the trusted host. Use separate requester, reviewer and
  unauthorised test identities. Record only sanitised outcomes and statuses.
- Submit a staging Access request. Read it as the requester with
  `sotto access --org ORG my-requests`. Compare the displayed state with the
  staging reviewer queue and verify that the unauthorised identity cannot read
  the request or act on it.
- Approve and fulfil the request through the staging Access workflow. Read
  back the fulfilled state as the requester using
  `sotto access --org ORG my-requests --completed`. Verify the actor and
  environment binding. Check that the requester can delegate their own
  fulfilled request and that pending, foreign and environment-mismatched
  requests cannot be delegated. Use disposable grants and inspect the
  parent and Access request linkage with `sotto broker ls`.
- Remove the staging environment grant in Sotto and verify that the
  affected identity loses the intended access. Explicitly revoke the
  corresponding local child grant with `sotto broker revoke CHILD_ID` and
  verify the revocation with `sotto broker ls`. On older brokers, Access changes alone leave local grants active. Revocation blocks new reservations
  and cannot cancel requests already reserved. These Access checks require
  no provider prompts.

## Optional paid provider smoke

- Obtain explicit approval for one paid request. On the trusted host, use a
  disposable staging credential and a short-lived grant limited to one
  approved model, one request, and 32 output tokens per request and in total.
  Use a model that supports that output limit. Keep the credential and
  grant ID with the host. Install the tested Python wheel in the sandbox
  before launch.
- The trusted launcher starts `sotto broker serve --grant GRANT_ID` on the
  host and starts the sandbox process with
  `python3 -I provider_smoke.py --allow-paid-request MODEL`. Connect the
  broker's binary stdout to the sandbox's stdin with one private pipe.
  Connect the sandbox's binary stdout to the broker's stdin with a second
  private pipe. Use blocking streams and close unused pipe ends in both
  children and the launcher. Keep stderr separate from the protocol pipes.
  Give the sandbox only the pipe endpoints, with no network or access to
  the host vault, keychain, Sotto storage or launcher.
- Set a finite end-to-end deadline in the launcher. On timeout, close the
  pipes, terminate and reap both processes, and record a timeout. Handle
  premature broker exit as a failure. Never retry automatically. A failed
  or timed-out run may already have reserved tokens or incurred a charge.
  Revoke the grant after the run and record only the exit status, safe
  stderr status and relevant reservation counts. Keep protocol traffic out
  of logs.
- Expect exit status 0 for a valid text reply, 1 for a broker failure and
  2 if the invocation lacks explicit opt-in or setup fails. Keep this
  smoke out of CI and separate from any paid prompts used for evaluations.

## Offline checks

With the Python wheel already installed in the active environment, run
`python3 -m unittest discover -s sdk/qualification` from the checkout.
The tests launch the smoke against mock pipes. They need no broker,
credentials or network.

## Rehearse recovery without staging access

Use a disposable checkout. The following test supplies synthetic Access
decisions and provider responses in memory. It needs no login, keychain
entry, network connection or paid request once dependencies are available.

```sh
cargo test --locked -p sotto-cli --lib broker::tests::access_recovery_and_a_lost_reply_preserve_shared_reservations
```

The test starts with Access unavailable, restores it, loses the client
reply after one successful dispatch and opens a fresh store connection.
It verifies that both budgets retain the charge, that a queued second
request was never sent and that a missing grant then revokes the child.

For a live qualification, record the CLI version, platform, date and
sanitised outcomes separately from fixture results. Use the Access procedure
above first. With v0.14.0 or later, sign in again on each upgraded host.
During an issuer outage, expect a blocked dispatch and unchanged reservations.
After access is restored, use a fresh grant for the separately authorised
provider check. An authenticated response confirming grant removal revokes
the child on its next check. A timeout alone cannot confirm removal.
Do not infer provider availability or production readiness from a fixture run.
