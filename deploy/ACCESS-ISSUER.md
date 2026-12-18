# Configure the Sotto Access issuer

The Access issuer is available on self hosted Sotto and on explicitly configured Cloud pilot deployments. Configure GitHub OAuth and use the same HTTPS origin for `SOTTO_PUBLIC_URL` and `SOTTO_WEB_ORIGIN`. Set these variables in the Sotto server environment.

| Variable | Value |
| --- | --- |
| `SOTTO_ACCESS_CLIENT_ID` | The identifier assigned to the Access deployment |
| `SOTTO_ACCESS_CALLBACK_URL` | The exact HTTPS callback served by that deployment, with no query or fragment |
| `SOTTO_ACCESS_DEPLOYMENT_PUBLIC_KEY_FILE` | Path inside the server to the deployment's P-256 public key in PEM format |
| `SOTTO_ACCESS_ISSUER_PRIVATE_KEY_FILE` | Path inside the server to Sotto's separate PKCS#8 P-256 private key in PEM format |
| `SOTTO_ACCESS_ISSUER_PREVIOUS_PUBLIC_KEY_FILE` | Optional path to the previous issuer's P-256 public key in PEM format |
| `SOTTO_ACCESS_SETUP_CALLBACK_URL` | Enables connection management. Set a separate exact HTTPS URL on the registered Access application's origin for the setup handoff. |

Mount keys as read-only files and keep private keys readable only by the service that uses them. The Access service holds the deployment private key. Sotto holds the issuer private key. Restart Sotto after changing the registration or key files.

For Docker Compose, add an override alongside `docker-compose.prod.yml`. Keep the registration settings in a local `access-issuer.env` file and use paths under `/run/sotto-access` for the public and private key variables.

```yaml
services:
  server:
    env_file:
      - access-issuer.env
    volumes:
      - ./access-issuer-keys:/run/sotto-access:ro
```

Include both Compose files when starting or updating the deployment.

The issuer is `SOTTO_PUBLIC_URL` followed by `/integrations/access/oidc`. Append `/.well-known/openid-configuration` to retrieve discovery. Caddy forwards discovery, JWKS, authorisation and token requests through the existing unauthenticated rate limit.

The registered client requests the `openid` scope with S256 PKCE, a nonce and browser state. Access verifies the returned state against its browser session before exchanging the code. Codes expire after 120 seconds and are consumed atomically. Authenticate the token exchange with ES256 `private_key_jwt` using the issuer URL as the sole audience. Use an assertion lifetime of at most 120 seconds and a unique assertion ID. The returned identity subject is the existing Sotto user ID. The required OIDC access token is opaque and grants no Sotto API access. [OpenID Connect Code Flow](https://openid.net/specs/openid-connect-core-1_0.html#CodeFlowAuth)

## Cloud pilot eligibility

Set `SOTTO_CLOUD_ACCESS_PILOT=1` in `deploy/.env` when using production
Compose. Keep the issuer registration and setup callback in the override's
`access-issuer.env` file. Compose passes the flag to the server and defaults to
`0`. For deployments without Compose, set the flag in the Sotto server environment.
Set `SOTTO_CLOUD_ACCESS_PILOT_ORGS` in the same environment to the comma
separated organisation IDs admitted by the operator. The default list is
empty. Restart Sotto to apply list changes. Self hosted deployments keep the
existing setup and metadata contract.

An eligible current owner selects **Enable Access** on the organisation's team
panel and completes the handoff in Access. The confirmed connection records
the organisation's opt-in. Starting or confirming enrolment or a rotation
requires collaboration eligibility. Owners can still disconnect after loss
of coverage or admission.

Current members can use **Open Sotto Access** after confirmation. The link
opens that organisation's connection page on the registered Access origin.
Access runs its existing sign-in flow and checks membership again. Removing an
organisation from the list pauses launch and metadata access. Keep the issuer
registration and pilot flag configured so owners can still revoke credentials.

For each protected Access read or action, query
`GET /integrations/access/v1/orgs/{org_id}/members/{user_id}/eligibility` with
that organisation's Access bearer credential. Sotto checks current membership
and evaluates the actor through the person eligibility policy. The response
contains four decisions. Access also checks its request relationship, current
role and workflow state before acting.

| Actor state | Submit | Review | Read authorised history | Withdraw own open request |
| --- | --- | --- | --- | --- |
| Paid or renewal recovery | Yes | Current admin or owner | Yes | Yes |
| Export only | No | No | Yes | Yes |
| Free, pending initial payment or expired | No | No | No | No |

During the export window, a member can still read their own history and withdraw
their own pending or approved request. A current admin or owner may read
organisation history. An unavailable eligibility result supplies no permission.
A current owner can always disconnect through Sotto even after eligibility expires.
Disconnect revokes the active and staged credentials without contacting Access.

## Change keys

During a planned issuer rotation, keep the old public key published in JWKS with the previous-key setting while switching signing to the new private key. Publish the old public key until existing ID tokens have expired and allow for the clients' clock tolerance and key caching. Remove the previous-key setting and restart to withdraw that key. Revoke a compromised issuer key immediately and coordinate session revocation with Access.

For deployment key rotation, coordinate a switch of Access's private key and Sotto's registered public key. Sotto accepts one deployment public key at a time. The previous deployment key and authorisation codes tied to its registration cease to work after the switch.

## Manage an organisation connection

With a setup callback configured, a current owner can inspect the connection or start, rotate or disconnect it through the version 1 API. A start or rotation returns a URL with a one-time code in the fragment. The Access setup page can read the fragment, clear it from the address bar and pass the code to its own backend. The backend signs the redemption request and receives a credential that stays staged for up to ten minutes. An unused handoff code also expires after ten minutes.

After storing the credential, Access signs both verification and confirmation requests containing the credential. Sotto activates the credential only after verification and confirmation. After a lost response, sign a new confirmation for the same attempt to retrieve the current receipt. The version 1 contract lists the conflict codes for expired, superseded and revoked attempts. Recent terminal outcomes are retained without code or credential hashes and pruned on the next setup after 24 hours. Start a fresh owner handoff to continue.

Routine rotation leaves the existing credential active until the new credential is confirmed. Owners can start, rotate, refresh status and disconnect from the organisation team panel. Disconnect revokes active and staged credentials directly in Sotto. Sotto records the outcome against the prior deployment registration independently of the organisation row. The owner status reports an expired pending attempt so the owner can restart setup or rotation. A change to the registered deployment key or callback invalidates credentials bound to the previous registration. An owner can rotate or disconnect that connection.

## Read workflow metadata

Send the active organisation credential as a bearer token. It authorises read-only checks of membership and role, environment ownership, request readiness and grant presence for that organisation. The readiness lookup reads all four facts from one database snapshot. A current admin or owner can review another person's request even if they have no grant for the environment.

A successful response can confirm absent membership or an absent grant. An out-of-scope environment returns `404` with `not_found`. A revoked or invalid credential returns `401`, and a failed server lookup returns a server error. Treat both errors as unavailable workflow facts until Access can verify the current state.

The [version 1 OpenAPI document](../contracts/access/v1.openapi.yaml) specifies the connection and workflow metadata operations and includes example responses.

## Send someone to Sotto

Build these links on the configured public Sotto web origin. Substitute the opaque organisation
and environment IDs from the workflow. Each ID accepts 1 to 128 ASCII letters, digits, underscores
or hyphens. The links carry no request details, credentials, key material or return address.

| Action in Access | Sotto browser path |
| --- | --- |
| Appoint a reviewer | `/app/orgs/{org_id}/members` |
| Open in Sotto or issue a grant | `/app/orgs/{org_id}/environments/{env_id}` |

When nobody else can review a request, an owner or admin opens the members link, signs in and
unlocks their vault. They select **Make admin** beside a trusted member's user ID and confirm.
If the person has yet to join, use **Invite by email** first. That person needs a Sotto account.
Appointment gives the member organisation admin permissions and makes them eligible to review
another person's request, including one for an environment they cannot decrypt.

A grant issuer opens the environment link, unlocks with their own account, selects the recipient's
user ID under **Share this environment with** and chooses **Share**. The issuer must be an admin or owner with the
environment key and the recipient must have published their account key. From the synced project
directory, the equivalent command is `sotto --env <environment-name> grant <user-id>`.
The requester can then use **Open in Sotto**, sign in and unlock to view the environment.
Opening the link leaves secret values concealed until the user chooses one. A stale link or an
environment belonging to another organisation displays an unavailable message.

## Check connection and purge status

Use a fresh registered deployment signature for each bodyless
`GET /integrations/access/v1/orgs/{org_id}/connection-status` request. This lookup stays available
after the organisation credential is revoked. It reports `connected`, `disconnected`,
`deletion_pending` or `purged` for a previously linked organisation. A cancelled deletion returns
the surviving organisation's current connection state. Only `purged` authorises permanent
cleanup in Access. Treat a missing prior link, an invalid proof or an unavailable result as an
unverified lookup.

The currently configured registration can read evidence from its own completed handoffs. Changing
the registered deployment key or callback requires a new owner handoff for surviving organisations.
Keep any older records unavailable until the deployment can verify their status.

Sotto keeps the prior link and minimal completed purge receipts without automatic expiry so a
disconnected Access instance can verify deletion whenever it returns. Limit self-hosted Access
backups to 30 days for the Release 1 restore procedure. An older Access backup stays unavailable
until its organisations can be checked against Sotto. Keep Sotto recovery points and the newest
cumulative sidecar through that window and follow the [organisation deletion runbook](ORGANISATION-DELETION-RUNBOOK.md#isolated-restore-rehearsal)
before admitting traffic to restored services.

## Delegate workflow access to the Access CLI

Set `SOTTO_ACCESS_WORKFLOW_DELEGATION=1` on an issuer with an existing Access registration to enable the experimental v1 issuer capability. It defaults to off. This capability serves the first-party `sotto access` CLI and uses the existing Access deployment client ID as its audience. The Access workflow API and the CLI commands have separate delivery steps.

With read delegation enabled, set `SOTTO_ACCESS_WORKFLOW_ACTION_DELEGATION=1` to allow a separate `workflow:act` consent. This flag defaults to off. Access must also enable its workflow API and workflow actions for the registered deployment. The issuer enforces the requested scope throughout consent, token exchange and signed introspection. Access checks current organisation and request permissions for each action.

All routes below are under `/integrations/access/workflow/v1` on the configured Sotto origin.

| Endpoint | Contract |
| --- | --- |
| `GET /metadata` | Returns version 1, the Sotto issuer, registered audience, client ID `sotto-access-cli`, default scope `workflow:read`, the optional `action_scope` field when enabled, the endpoint URLs and `access_origin`, the HTTPS origin of the Access login callback in `SOTTO_ACCESS_CALLBACK_URL`. A disabled capability returns 404. |
| `GET /authorize` | Accepts `client_id`, `response_type=code`, `scope=workflow:read` or the separately enabled `scope=workflow:act`, `redirect_uri`, `state`, `code_challenge` and `code_challenge_method=S256`. Use a fresh base64url-encoded 32-byte state and verifier. Redirects require `http://127.0.0.1:<port>/access/callback` with an explicit ephemeral port and no query or fragment. |
| `POST /consent` | Browser form only. The signed-in person chooses Allow or Cancel. Its nonce is single use and bound to the browser session. Allow returns a single-use code and the original state. Cancel returns `error=access_denied` and the original state. |
| `POST /token` | Form parameters are `client_id`, `grant_type=authorization_code`, `code`, the exact `redirect_uri` and `code_verifier`. Returns an opaque bearer token, `expires_in`, `scope`, the registered `access_origin` and `sub`, the consenting Sotto account ID. Clients compare the origin with discovery before sending the bearer. For a CLI action, the subject must match across read and action consent. Invalid or reused codes return `invalid_grant`. |
| `POST /introspect` | The registered Access deployment sends a body-signed JSON request containing `token` using the existing deployment proof profile. Returns `active`, and for active tokens also `iss`, `sub`, `aud`, `client_id`, `scope`, `version` and expiry `exp` in Unix seconds. |
| `POST /revoke` | Accepts a form containing the opaque `token`. CLI sign-out calls this endpoint and discards local credentials. The response is idempotent and revocation remains available while new delegations are disabled. |

Consent expires after five minutes, the code after two minutes and the token after at most fifteen minutes. Sign-out of the consenting browser session invalidates its outstanding codes and tokens. A new session requires a new consent. Turning the feature off prevents both new authorisations and successful introspection. Tokens use their original expiry if the feature is re-enabled.

Set `SOTTO_ACCESS_WORKFLOW_ACTION_DELEGATION=0` to pause action authorisation and action token introspection while leaving read delegation available. Migration 0082 records each delegation’s scope and treats existing rows as `workflow:read`. In a deployment where multiple issuers share a database, keep action issuance off until all issuers serving authorisation and introspection recognise migration 0082 and enforce the stored scope. Confirm introspection reaches only those builds before enabling actions or relying on the pause flag.

For Compose, change the flag in `access-issuer.env` and recreate the server. From `deploy/`, run the following with the actual override filename. Caddy then resolves the recreated server.

```sh
docker compose -f docker-compose.prod.yml -f docker-compose.access-issuer.yml up -d --force-recreate server
docker compose -f docker-compose.prod.yml -f docker-compose.access-issuer.yml restart caddy
```

Set the flag to `0` to pause delegation on the current build. The delegation migrations are applied at boot even when both flags are off. After migration 0082, use a build that recognises it to roll forward without losing writes and keep the feature paused. If the prior binary is required, stop writes, preserve the current database, and restore the verified pre-upgrade backup into a separate database. Reconcile writes made after that backup before switching traffic. [Restore verification](README.md#restore-verification)

Managed backups preserve the delegation table schema and omit its transient rows. When restoring another archive that includes migration 0081, clear `public.access_workflow_delegations` in the isolated recovery database before starting Sotto or reopening traffic. This invalidates CLI consent, codes and tokens from the archive so a revoked credential cannot become active again. CLI users authorise again after recovery.

Access should introspect on each workflow API request and fail closed if the issuer is unavailable. It checks the audience, version and exact scope for the operation. Read endpoints require `workflow:read` and action endpoints require `workflow:act`. Access then applies current membership, Cloud eligibility and request relationship rules. A token carries identity, never an organisation role or permission to act on a request. Organisation credentials and the existing browser OIDC flow retain their separate contracts.
