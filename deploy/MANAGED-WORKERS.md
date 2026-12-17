# Managed MCP workers

Use a dedicated execution host for trusted code. The sync server handles ciphertext.
Keep the checkout, approvals, OS keychain and execution account on a separate machine.
The operator provisions a local worker and attaches a trusted stdio transport to it.
No remote caller chooses the checkout, session ID or command line.

## Provision a worker

Install a build with `sotto mcp --worker-file`. Use a separate OS account and isolated
host per trust boundary. Keep the checkout and its dependencies immutable during a
deployment. Review [task permissions and approval](../AGENT-WORKFLOWS.md) first.
Use version 2 tasks with minimal secret lists and environment inheritance disabled.
Sotto does not sandbox approved code. It can disclose any data it receives.

Run these commands as the execution account in the exact checkout used for service.
This example assumes an operator has created a private directory outside the
checkout at `/var/lib/sotto-runner/assignments`, with no untrusted writers.
Use the same home, data directory, executable search path and OS credential store
when serving. Install jq and use Bash.

```bash
set -euo pipefail
umask 077
cd /srv/sotto/project
sotto task validate
parent=$(sotto session create --name team --tasks lint --env dev \
  --ttl 30m --max-runs 10 --json | jq -er .id)
worker=$(sotto session delegate "$parent" --name reviewer --tasks lint \
  --env dev --ttl 10m --max-runs 2 --json | jq -er .id)
assignment=/var/lib/sotto-runner/assignments/reviewer
temporary=$(mktemp "$assignment.XXXXXX")
printf '%s\n' "$worker" > "$temporary"
mv -f "$temporary" "$assignment"
```

Record the parent ID for revocation. Delegation creates no task approval. For
execution, unlock and approve the reviewed task interactively on the host. A
headless service must have access to the same unlocked OS keychain. If that
is unavailable, stop deployment. Never send unlock material through MCP.

## Start and rotate

Configure the transport to start this exact command in the checkout for each connection.

```sh
exec /usr/local/bin/sotto mcp --worker-file /var/lib/sotto-runner/assignments/reviewer
```

The file holds one delegated worker UUID. A root session, invalid file or
inactive assignment fails startup. The server reads it once. Replacing it
affects new connections only. Revoke the old worker with
`sotto session revoke "$worker"` before replacement to block further launches
on existing connections. Use `sotto session revoke "$parent"` to stop new launches
across the team. Neither interrupts an already running process.

Inspect `sotto session ls --json` on the execution host to check remaining
attempts and revocation. For rollback, disable incoming connections, revoke
the parent, drain running tasks and lock the vault before replacing the build.
Never fall back to an unscoped MCP server.

For a remote connection, follow the [OpenSSH worker deployment guide](agent-worker/README.md).
