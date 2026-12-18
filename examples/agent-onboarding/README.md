# Disposable Sotto agent project

This example uses Python 3 and the Sotto CLI with `task` and `mcp` support. The task
checks for one synthetic value in `dev` and communicates only through its exit code.
It uses the Python standard library and makes no network requests.

## Create an isolated project and store

**Use a separate OS user or a disposable VM with its own OS credential store.**
Run both the terminal and the MCP host there. `SOTTO_DATA_DIR` isolates the files
and task approvals. Sotto uses the same `sotto` service and credential names across
data directories in the same OS credential store. Initialising or locking the demo
under your usual OS user can overwrite its Sotto key or clear its cached session.

On Linux, use a session with an unlocked Secret Service credential store. If you
use the published Sotto 0.12.0 Linux ARM64 binary, use a distribution with glibc
2.39 or newer, such as Debian 13. Check that `sotto --version` works before setting
up the project.

Run one of these blocks from the Sotto repository root in a disposable terminal.
The temporary project and data directory are siblings so the host can open the project alone.

On macOS or Linux:

```sh
demo="$(mktemp -d)"
mkdir "$demo/project" "$demo/data"
cp examples/agent-onboarding/sotto.tasks.toml examples/agent-onboarding/check_fixture.py "$demo/project/"
cd "$demo/project"
unset SOTTO_PASSWORD SOTTO_TOKEN SOTTO_SECRET_KEY
export SOTTO_DATA_DIR="$demo/data"
printf 'Project: %s\nData: %s\n' "$PWD" "$SOTTO_DATA_DIR"
command -v sotto python3
```

On Windows PowerShell:

```powershell
$demo = Join-Path ([System.IO.Path]::GetTempPath()) ([guid]::NewGuid().ToString())
$project = Join-Path $demo 'project'
$data = Join-Path $demo 'data'
New-Item -ItemType Directory -Path $demo, $project, $data | Out-Null
Copy-Item -Path 'examples/agent-onboarding/sotto.tasks.toml', 'examples/agent-onboarding/check_fixture.py' -Destination $project
Set-Location -LiteralPath $project
Remove-Item Env:SOTTO_PASSWORD, Env:SOTTO_TOKEN, Env:SOTTO_SECRET_KEY -ErrorAction SilentlyContinue
$env:SOTTO_DATA_DIR = $data
"Project: $project"
"Data: $data"
Get-Command sotto, python
```

On Windows, change `executable` in the copied task file to `"python"` if that is how
your Python 3 installation is named. Check the version and resolved path before approving.
Use an absolute interpreter path in the declaration if the host and terminal have different
`PATH` values. In TOML, a single-quoted path preserves Windows backslashes.

## Initialise and discover

```sh
sotto init --name agent-onboarding --env dev
sotto unlock
sotto set SOTTO_ONBOARDING_FIXTURE --env dev
sotto task validate
sotto task ls
```

Before initialising, check that the data path printed by the setup block points to
the temporary directory you just created.
Choose a disposable master password and enter `synthetic-onboarding` at the hidden
`set` prompt. Keep the disposable identity and its Emergency Kit local. Use only
synthetic data for this exercise.

Follow the [host setup](../../AGENT-WORKFLOWS.md#connect-an-mcp-host) with the temporary
project and data paths. Ask the agent to list the Sotto tasks. Expect `check-fixture`
in `dev`. Discovery works after `sotto lock` as well. If you request a run before
approval, Sotto should refuse it.

## Connect a delegated worker

If you already have a delegated session, run one of these commands from the
project. Replace the example UUID or external worker file with your assignment.
Skip this section for the single-task walkthrough.

```sh
sotto agent setup gemini --session aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa
sotto agent setup claude-project --worker-file /absolute/path/outside/project/worker
sotto agent setup stdio --session aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa
```

Review the printed entry and merge it into the project's
[Gemini CLI settings](https://geminicli.com/docs/tools/mcp-server/) in
`.gemini/settings.json` or [Claude Code configuration](https://code.claude.com/docs/en/mcp)
in `.mcp.json`. Start Claude Code from the project root. Keep machine-specific
paths and assignments out of version control. Remove the entry when you finish.
Setup neither edits these files nor approves any tasks.

For a custom harness, parse the `stdio` output as JSON. Launch the trusted
`command` with the literal `args` array in `cwd`, adding any supplied `env`
values to the worker's restricted environment. Connect stdin and stdout to
the MCP client without invoking a shell. The server checks the assignment
at startup, so a revoked session cannot silently fall back to unrestricted access.

## Approve, verify and clean up

Read the copied task declaration and Python file. Review the resolved interpreter,
arguments, directory, environment and timeout shown at the local approval prompt.

```sh
sotto task approve check-fixture --env dev
sotto unlock
sotto task run check-fixture --env dev
```

To let the CLI manage the execution session, you can replace the last command
with the following invocation.

```sh
sotto session run --name rehearsal --tasks check-fixture --env dev --ttl 5m --json
```

For multiple approved tasks, supply distinct names in order, for example
`--tasks lint,test`. The CLI checks the whole list before starting, then checks
each launch again. It creates a fresh session with one attempt per listed task,
stops on the first failure and revokes the session before reporting the result.
Earlier tasks may already have changed files. There is no rollback or automatic retry.
Use this command only for a new workload. Keep an existing worker assignment
pinned to its original ID.

Check both `status` and `revoked` in the JSON report. If cleanup fails, the
command exits unsuccessfully with `revoked: false` and keeps the task results.
Retry revocation using the returned session ID. Repeating the sequence can
repeat earlier side effects. Use `sotto session status <id> --json` to check
the session afterwards.
If the supervisor is killed before cleanup, find the session with
`sotto session ls` and use `sotto session revoke <id>`. The lifetime limits
new launches even after a crash. It does not terminate running tasks.

Ask the agent to run the declared `check-fixture` task in `dev` through Sotto. Expect
a generated success result with exit code zero. The value is absent from the result.
Revoke the approval while the vault is still unlocked.

```sh
sotto task revoke check-fixture --env dev
```

Ask the agent to list the tasks and try `check-fixture` in `dev` once more. Expect
discovery to still list the task and execution to be refused because it lacks
a current approval. Then run `sotto lock` in the terminal.

Stop the host session and remove its disposable Sotto server entry if stored outside
the project. Close the disposable terminal and delete the temporary parent directory
you created, including its project and local data. If you saved the disposable Emergency
Kit elsewhere, remove that copy too.

Finish by discarding the disposable VM or OS user and its dedicated credential store
when you no longer need it. Deleting the temporary files leaves OS credentials behind.

See [Check task policy in CI](POLICY.md) for a versioned policy and JSON reports.

## Inventory sessions across runners

Run `sotto session fleet` from each managed checkout with the same OS account and
Sotto data directory as the runner. Omit `--env` for all local environments.
For a development fleet, save one snapshot per runner in a restricted directory
outside the checkout. Give each file a distinct name from your runner inventory.

```sh
sotto session fleet --env dev --json > "$reports/runner-01.json"
```

The version 1 report includes the project ID, environment filter, counts by
state and one row per session. A null parent ID identifies a parent. Worker
budgets already reflect the parent's remaining attempts. Adding those budgets
would count shared attempts twice. An active session can still lack approval
or an unlocked vault.

Collect the files through your existing CI artefact channel. For example, use
`jq` to compare active and terminal session counts across runners.

```sh
jq -s 'group_by([.project_id, .environment]) | map({
  project_id: .[0].project_id, environment: .[0].environment,
  reports: length, active: (map(.counts.active) | add),
  revoked: (map(.counts.revoked) | add),
  expired: (map(.counts.expired) | add),
  exhausted: (map(.counts.exhausted) | add)
})' "$reports"/*.json
```

Use a fresh directory for each collection. Check each command succeeded and
match the filenames against the expected runners before interpreting totals.
An offline host contributes no report. Keep the runner identity alongside each
snapshot for follow-up. Reports contain session IDs and environment names.
Restrict access and delete them when the review is complete. Sotto does not
contact other hosts or upload the inventory.

## Inspect the local session audit trail

Run these commands from the same checkout and data directory as the launcher.
Replace the example ID with the worker's own session ID.

```sh
sotto session audit
sotto session audit --session aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa --limit 50 --json
```

Events appear newest first by insertion ID. Each includes a Unix timestamp
in milliseconds, a session ID and, for workers, their parent ID. An exact
parent filter excludes child events. The default limit is 20.

| Event | Meaning |
| --- | --- |
| `created` | A parent session was created. |
| `delegated` | A worker received part of its parent's scope. |
| `claimed` | A launch attempt consumed budget for the named task. The program may still fail to start. |
| `revoked` | The session was directly revoked. Revoking a parent also blocks its workers without separate events. |

A worker claim appears once even though it charges both budgets. Use
`sotto task history` for completed outcomes. Denied requests and rolled-back
claims leave no charge. The rehearsal checks that its unapproved requests
produce no claims.

The local approvals database keeps the latest 1,000 events across projects.
It contains plaintext metadata and can be changed by the local user. Older
clients do not write events. A missing event cannot prove that a task never
ran. If recording fails, creation, delegation and claims roll back. Revocation
takes priority and can succeed with a warning if the event cannot be saved.

## Revoke a group of sessions

On the runner that owns the sessions, check the project and environment with
`sotto session ls --json`. Review the parent IDs first. Revoking a parent
blocks all its workers, including workers created since your last check.
Select individual workers to leave their siblings running.

Replace these example IDs with one to 100 distinct lowercase session UUIDs
from the same checkout and environment. Preview the exact selection first.

```sh
first=aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa
second=bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb
sotto session revoke-many "$first" "$second" --env dev --json
```

Check the environment and target IDs before applying. The preview reserves
nothing. The command checks every ID again and rejects the whole batch if
any target is unavailable or outside that scope.

```sh
sotto session revoke-many "$first" "$second" --env dev --apply --json
sotto session status "$first" --json
sotto session status "$second" --json
```

The version 1 response reports `applied` and lists targets in input order.
Each `already_revoked` flag describes direct revocation before the operation.
A worker blocked by a parent can still have a false flag. Repeating the same
selection is safe. Only new direct revocations generate audit events, and
an audit failure does not undo revocation. Check status after an interrupted
command. This operation prevents future launches. It leaves running processes
and task approvals alone. Repeat separately on other runners as needed.

## Automated rehearsal without a vault

From the repository root, build the CLI and run the rehearsal with Python 3.11 or
later.

```sh
cargo build --locked -p sotto-cli --bin sotto
python3 scripts/agent-rehearsal.py target/debug/sotto
```

On Windows use `python scripts/agent-rehearsal.py target/debug/sotto.exe` after
the build.

The script copies `rehearsal.sotto.toml` as `sotto.toml` and uses the example task
declaration in a temporary project. It substitutes the current Python interpreter
and a launch probe that writes a marker inside that project if it runs. The
temporary data directory starts empty. Doctor and host setup discover the project,
and `task check` reports `approval_required`. The rehearsal parses all six
setup formats and checks discovery and approval denial through Codex's launch
configuration. It then launches each configuration with a session ID and again
with a worker file. Only the delegated task should appear. An unapproved run
must leave the marker absent, and restarting after parent revocation must fail. It uses no installed agent host,
vault credentials or OS credential store. The temporary project and data are
removed on exit.

GitHub Actions runs the rehearsal on Linux and Windows for pull requests and
adds macOS for pushes to `main` and manual runs.
