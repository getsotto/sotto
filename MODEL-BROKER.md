# Local model broker

Use this for a text evaluation when the evaluator must never receive the provider key.
A trusted launcher runs Sotto on the host. It gives the evaluator in a separate sandbox
only two pipes, one for requests and one for replies. Each broker process serves one grant.

For a remote GitHub Actions job, follow the [customer-hosted runner guide](WORKLOADS.md#customer-hosted-model-runner).

Use the [Python and TypeScript clients](sdk/README.md) to exchange text over these pipes.

## Before granting access

Disable direct network access in the sandbox. Keep the host keychain, Sotto data directory,
host processes and command execution outside its reach. A process running as your usual
unrestricted user can invoke Sotto itself. The broker does not create this isolation.
Keep host diagnostics separate from the reply pipe. Run the broker from the trusted
checkout where you created the grant.

The evaluator controls the prompt and can send anything it can read to the approved provider.
Limit its inputs accordingly. Use a dedicated provider key with a provider-side spending
limit where available. Prompts go directly to the provider. Sotto Cloud is not involved.

## Start a session

In the trusted checkout, choose an existing vault entry in the intended environment.
Pass its name only. The operator is responsible for matching the credential to the provider.

```sh
sotto --env dev broker grant --provider openai --credential OPENAI_API_KEY \
  --models gpt-4.1-mini --ttl 30m --max-requests 10 \
  --max-output-tokens 512 --total-output-tokens 2048
```

Copy the JSON result's `id` into the launcher's configuration. Unlock Sotto on the host
and have the launcher start `sotto broker serve --grant <id>`. Send one JSON object per line
to its standard input. For example, the following request reserves 128 output tokens.

```json
{"model":"gpt-4.1-mini","input":"Name the capital of Portugal.","max_output_tokens":128}
```

Each reply contains either `{"text":"Lisbon"}` or an `error` code. Treat text as untrusted.
Invalid input gives `invalid_request`, policy failures give `denied`, and an unavailable
vault entry or locked vault gives `unavailable`. Transport failures and unsupported
responses give `provider_error`. Lines over 64 KiB including the newline close the channel
after the error. Input text is limited to 16 KiB and provider responses to 1 MiB.

The OpenAI grant uses [OpenAI Responses](https://developers.openai.com/api/reference/resources/responses/methods/create)
at `https://api.openai.com/v1/responses`. The broker disables storage and
streaming in the request and accepts completed assistant text. For [Anthropic Messages](https://platform.claude.com/docs/en/api/messages/create),
create a separate grant with `--provider anthropic --credential ANTHROPIC_API_KEY` and an
approved Anthropic model name. The broker sends a single user message to
`https://api.anthropic.com/v1/messages`. It accepts assistant text ending with
`end_turn` or `max_tokens`, so the text may be truncated.

The caller cannot supply
headers, URLs, tools or additional request fields. Redirects and proxy settings are disabled.

## Inspect and stop

Run `sotto broker ls` in the same checkout to see limits, expiry in Unix milliseconds,
revocation, requests and reserved output tokens. Local records include the entry name,
models and environment. They omit key values, prompts and replies. Each request looks up
the selected entry again, so rotation takes effect on the next lookup.

Limits are shared across processes. Grant up to 24 hours, 10,000 requests, 32,768 output
tokens per request and 10 million output tokens overall. Choose up to 32 exact model names.
Provider minimums and supported options still apply. The full requested allowance is charged
before sending, even on failure. These counters measure reservations. They cannot establish
actual usage or a monetary cap.

Run `sotto broker usage` to get a versioned JSON snapshot for this checkout.
The `totals` object and each row in `providers` count root grants and their
reservations, including expired and revoked grants retained in the local store.
The `delegated_requests` and `delegated_reserved_output_tokens` fields show the
part already charged to parents. Do not add them to the totals. Remaining
allowances exclude revoked, expired and exhausted grants. Request and token
limits are separate ceilings. Reaching either one stops dispatch.

The report needs no provider connection or vault unlock. It omits grant IDs,
entry names, environments, models, prompts and replies. It measures local
reservations across the checkout, irrespective of the selected environment.
It cannot tell you what a provider generated or charged.

Run `sotto broker revoke <id>` to prevent further reservations. Revocation and expiry cannot
cancel a request already reserved. Close the pipes when the evaluation ends.

Grant creation requires an existing local environment. The grant binds to its ID and
sealed vault key. Replacing the environment or rewrapping its key requires a new grant.
The host pins the database at launch. Stop the broker before replacing the database.
Moving the checkout or redirecting the data directory blocks further requests while the paths differ. After a checkout move,
use `sotto broker revoke <id> --moved` in the same project with the original data directory.
This allows revocation by ID across checkout paths. It grants no permission to run requests.

## Restoring a backup

Stop all brokers and revoke old grants before restoring the vault or local approval data.
Restoring the original sealed key can make an unexpired grant match again, even if the
approval database is unchanged. An approval backup may predate a revocation or recent
reservations. Check and revoke restored grants before reconnecting evaluators, then
issue fresh grants with the remaining allowance. The local counters cannot detect rollback
of the approval database by the host.

## Lower a running broker’s budget

From the same checkout, use the root grant ID from `sotto broker ls`.
For example, to reduce a grant to at most three requests and 512 reserved
output tokens over its entire lifetime, run

```sh
sotto broker tighten ROOT_ID --max-requests 3 --total-output-tokens 512
```

You can omit either limit to keep its current value. Each supplied limit
must be positive and cover previous reservations. At least one must decrease
and neither may increase. If either value is invalid, neither changes.
For example, after two requests reserving 300 tokens, the limits above leave
one request and 212 tokens, subject to the existing per-request limit.

The new limits apply to the next reservation across all brokers and children
sharing that root. They leave in-flight work and past reservations unchanged.
Use `sotto broker revoke` to stop a grant outright. Tightening requires no
provider call and cannot enforce a monetary spending limit.

## Delegate after an Access request

A trusted operator can link a narrower local grant to their own fulfilled Access
request. Use the checkout's exact organisation ID and a trusted Sotto issuer.
After upgrading, sign in again on the trusted host with `sotto login` using the same account and
HTTPS Sotto issuer you will use for the Access browser prompt. Upgrade both
the server and every broker host before delegating. Stop old brokers and revoke
old children first. Older clients do not enforce the online check, and updated
brokers reject legacy children without a recorded issuer and subject. New
children are stored separately and remain unavailable to older brokers.
Switching accounts or issuers in another data directory with the same OS
keychain can invalidate the saved login. Sign in again to restore the matching
account before retrying. Login and theme changes serialise updates to the
settings file and replace it atomically. The operating system keychain and the
file cannot be committed together. If login is interrupted between writes,
the broker refuses mismatched records. Run `sotto login` again to recover.

Find the request with `sotto access --org TEAM my-requests --completed` and the
parent with `sotto broker ls`. Substitute the IDs and an allowed model below.

```sh
sotto access --org TEAM delegate REQUEST_ID --grant PARENT_ID \
  --model gpt-4.1-mini --ttl 5m --max-requests 2 \
  --max-output-tokens 128 --total-output-tokens 256
```

The request must be **Fulfilled** for the same environment ID. An approval awaiting
a grant, a matching display name or visibility as a reviewer is insufficient.
Check the issuer, organisation, project, environment, entry name and limits at the
terminal. Confirmation defaults to no, including with `--json`. Access records
environment access. The operator separately authorises model use. Existing direct
grants remain available without this workflow.

Give the trusted launcher the child ID for `sotto broker serve --grant CHILD_ID`
or the hosted runner. Keep the parent and host storage outside the sandbox.
The child inherits the checkout, vault binding, provider and credential entry.
It allows one model, cannot outlive the parent and cannot delegate again.
Creation reserves no capacity. Each dispatch charges both grants atomically, so
other children or direct use may exhaust the parent first.

`sotto broker ls` includes `parent_id` and `access_request_id` on children.
Use `sotto broker revoke CHILD_ID` to stop one child, or revoke the parent to stop
all of them. The CLI checks the current Sotto environment grant when creating a child
and before each delegated dispatch, including on the GitHub runner. It uses
the host's saved login and checks the issuing server, account, organisation,
project and environment. The status route returns no vault material. No login
token is stored with the grant.

A matching response reporting no grant revokes the child locally. Missing
membership, an expired login, a server without the status route, an identity
mismatch or a network failure blocks dispatch without reserving tokens.
These failures can clear if access returns. A request already authorised can
finish. This is a point-in-time check, so a change between checks can go
unobserved. Closing an Access request alone does not remove a Sotto grant.
Revoke locally to stop a child immediately, even when the server is offline.
Direct broker grants continue to work offline.

## Pause delegations across an organisation

An owner or administrator can pause Access-backed broker delegations without
removing anyone’s environment grant. Members can read the policy with
`GET /orgs/{org_id}/agent-policy`. The initial response is
`{"delegations_enabled":true,"revision":0}` for new and existing organisations.

To pause, send `PUT` to the same route with `delegations_enabled` set to
`false` and the revision you just read. To resume, send `true` with the latest
revision. Each accepted write returns the next revision and records
`org.agent_policy_changed` with the actor, setting and revision. If another
administrator has already changed it, the server returns HTTP 409. Read the
current policy and review it before deciding whether to retry.

While paused, the server refuses the broker’s grant check with HTTP 403.
This blocks new delegations and the next dispatch by an existing child.
Resuming allows an unexpired child to run again if all other checks pass.
A pause leaves direct grants, offline tasks and requests already authorised
alone. Revoke a child separately if it must remain unusable after resumption.

Upgrade every server replica before relying on this control. Use brokers
that check the current grant at creation and dispatch (see [#1162](https://github.com/getsotto/sotto/pull/1162)).
Older offline implementations cannot enforce this policy.

## Independent review checklist

Use a disposable organisation, synthetic vault entries and a stub provider.
Record the commit, OS, server version, test names and result counts. Exclude
login material, prompts, replies and vault contents from the evidence.

| Boundary | What to verify | Evidence to collect |
| --- | --- | --- |
| Access to Sotto | A completed request for one user and environment cannot authorise another. Only the matching member can report a current grant. | Workflow eligibility tests and the server grant-status test with PostgreSQL |
| Sotto to broker | A revoked grant, a changed account, an offline issuer and a legacy child all stop before provider lookup. A direct grant still works offline. | Broker tests and a before/after comparison of parent and child counters |
| Concurrent dispatch | Two consumers racing for the final request get at most one reservation. A failed child debit also rolls back the parent. | Delegation concurrency and rollback tests |
| Interrupted execution | Losing a reply and reopening the store preserves both debits. A rejected request cannot spend capacity. | Reopen tests, exit statuses and reservation totals |
| Host to sandbox | Only the intended pipes cross the boundary. The launcher owns deadlines and process cleanup. | Launcher configuration review and offline client compatibility tests |

Review the checking interval and the trust placed in the host separately.
A compromised host, a restored database or continued use of an old broker
can invalidate these assumptions. Record any untested paths explicitly.
These checks prepare evidence for independent review. They do not certify
a deployment or replace an external audit.
