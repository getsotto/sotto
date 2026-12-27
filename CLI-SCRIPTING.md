# CLI scripting and exit status

This reference describes the current CLI behaviour. The Sotto error mapping lives in
[`Error::exit_code`](crates/cli/src/error.rs); argument parsing and process execution
are handled in [`main.rs`](crates/cli/src/main.rs).

## Sotto exit codes

For commands handled by Sotto itself, use the process status to distinguish broad error
categories. Several causes share a code, so a code does not identify one exact failure.

| Code | Meaning |
| --- | --- |
| 0 | The command completed without an error. This includes help/version output and some cancelled interactive prompts; it does not necessarily mean data changed. |
| 1 | Invalid input or configuration, an identity that is already initialised, or a quota/feature-gate rejection. |
| 2 | Command-line usage or missing-argument errors. Bare `sotto` also exits with 2 in a non-interactive session and prints help to stderr. |
| 3 | No project configuration (`sotto.toml`) was found, or a requested project, environment or secret was not found. |
| 4 | The store is locked, no identity is set up, or a cryptographic operation failed. |
| 5 | Storage, I/O, OS keychain, network/transport or server errors; a forbidden action; a legacy login response incompatible with the CLI; or an unavailable optional server capability. |
| 6 | A concurrent-modification conflict. |
| 7 | Hosted Cloud eligibility is required, or the server rate-limited the request. |

Normal argument-parser usage errors exit with 2; explicitly requesting `--help` or
`--version` succeeds with 0. Commands that offer interactive selection require arguments
in scripts rather than opening a picker when prompting is unavailable.

Runtime errors returned to the CLI's main handler are printed to stderr as
`error: <diagnostic>`. Argument-parser diagnostics also use stderr for usage errors;
explicit help/version output uses stdout. Other warnings and progress messages may
appear on stderr even when the command succeeds.

Keep diagnostics available for troubleshooting errors that share a code, but do not
parse their human-readable wording as a stable machine protocol. Where a command
provides `--json`, use that for its documented structured output; it does not replace
checking the process status.

## Capture the status immediately

This POSIX shell example lists environment metadata and discards stdout. It does not
request secret values or enable plaintext output. It expects an existing Sotto project
and whatever local access the command normally requires.

```sh
if sotto env ls --json >/dev/null; then
    status=0
else
    status=$?
fi

case "$status" in
    0) printf '%s\n' 'Environment list is available.' ;;
    2) printf '%s\n' 'Check command usage and required arguments.' >&2 ;;
    3) printf '%s\n' 'Check the project directory and selected resources.' >&2 ;;
    4) printf '%s\n' 'Check identity/unlock state and the diagnostic.' >&2 ;;
    5|7) printf '%s\n' 'Inspect the diagnostic before choosing recovery.' >&2 ;;
    *) printf 'Sotto exited with status %s.\n' "$status" >&2 ;;
esac

exit "$status"
```

Capture `$?` before running another command, which would replace it. The `if` form also
allows the failure to be handled when the surrounding script uses `set -e`. Avoid
`if ! sotto ...; then status=$?; fi`: inside that branch, `$?` is the status of the
negation, not the original command.

Do not retry automatically solely because the status is 5 or 7. Code 5 includes
permission and local storage errors as well as transport failures; code 7 includes
eligibility failures as well as rate limiting. Choose recovery from the operation and
its diagnostic, with an explicit retry policy where appropriate.

## Parse JSON after checking Sotto's status

`sotto env ls --json` writes an array of environment metadata to stdout. Each
entry has a string `name` and a boolean `active`. An empty list is `[]`. The
listing contains no secret values.

This POSIX shell script uses `jq` to print the environment names. It leaves
Sotto's stderr visible and runs the parser only after Sotto succeeds.

```sh
if metadata=$(sotto env ls --json); then
    printf '%s\n' "$metadata" | jq -r '.[].name'
else
    status=$?
    printf 'sotto env ls failed (exit %s).\n' "$status" >&2 || :
    exit "$status"
fi
```

- **Synthetic success (exit 0).** Sotto returns
  `[{"active":true,"name":"dev"},{"active":false,"name":"staging"}]`.
  The script prints `dev` and `staging` on separate lines.
- **Synthetic failure (exit 3).** Sotto reports a missing project configuration
  on stderr. The script reports `sotto env ls failed (exit 3).` on stderr and
  exits with 3 without invoking `jq`.

A direct pipeline from Sotto to `jq` gives the last command's status in POSIX
shell. Checking the assignment first preserves Sotto's failure status. After
Sotto succeeds, the parser's status becomes the script's status.

## Plain terminal output

Use `sotto --plain env ls` to suppress colour and decoration for one command.
For all Sotto commands in a shell, set a non-empty `NO_COLOR` with
`export NO_COLOR=1`. Piping stdout also suppresses styling automatically.
See [Output themes](README.md#output-themes) for styling details.

## `sotto run` and the launched program

`sotto run -- <command> [args...]` first prepares the secret environment and launches
the requested program. Configuration, unlock, environment preparation and launch
failures still use Sotto's mapping above. For example, an I/O error while launching the
program maps to 5.

Once the program launches, its exit behaviour takes precedence:

- **Unix:** Sotto replaces its process with the program using `exec`. The program's
  status and signal behaviour pass through. If `exec` fails, Sotto reports the launch
  error instead. Do not assume a universal numeric encoding for signal termination;
  the observing shell or process API determines how it is represented.
- **Other platforms:** Sotto starts the program, waits for it and exits with its numeric
  status. If the process API supplies no numeric status, the current implementation
  falls back to 1. A spawn/wait I/O failure is reported as a Sotto error.

For example, in a configured and accessible project on a system with `sh`:

```sh
sotto run -- sh -c 'exit 42'
```

After a successful launch, 42 is the program's status, not an undocumented Sotto error
category. A program may also return 1-7 for its own reasons. The number alone cannot
tell you whether Sotto failed before launch or the program returned that number.
Keep this distinction when handling failures in build scripts and CI jobs.

## Script project tasks

After checking out a Sotto project and installing the CLI, validate its manifest in CI
from the project root.

```sh
sotto task validate
```

Malformed TOML, unsupported versions, unknown fields, missing or invalid values,
duplicate task or environment names, and policy violations fail validation. A valid
manifest exits with status 0. The check does not open the vault or approval store.

<a id="task-discovery-json"></a>

Run `sotto task ls --json` to discover declarations. It returns an array sorted by
task name. Each item has `name` (the task name), `description` (what it does) and
`environments` (the allowed environments, in declaration order). Discovery works
without opening the vault or approval store.

```console
$ sotto task ls --json
[{"description":"Build the documentation","environments":["dev","staging"],"name":"build-docs"},{"description":"Run the test suite","environments":["dev"],"name":"test"}]
```

### Check whether a task can run

`sotto task check` checks the declaration, executable and local approval. It
does not open the vault or consume an approval. Only `session` approvals require
the current unlock identifier. Even a `ready` result starts no child process,
so `exit_code` is null. Execution repeats the checks and can still fail
if the vault is locked or the project changes.

**Current approval for `test` in `dev` · process status 0**

```console
$ sotto task check test --env dev --json
{"environment":"dev","exit_code":null,"reason":null,"status":"ready","task":"test"}
```

**Undeclared task `missing` · process status 3**

```console
$ sotto task check missing --env dev --json
{"environment":"dev","exit_code":null,"reason":"task_not_found","status":"blocked","task":"missing"}
```

**`prod` excluded by the task declaration · process status 1**

```console
$ sotto task check test --env prod --json
{"environment":"prod","exit_code":null,"reason":"environment_not_allowed","status":"blocked","task":"test"}
```

**Required `--env` omitted · process status 2**

```console
$ sotto task check test --json
{"environment":null,"exit_code":null,"reason":"environment_required","status":"blocked","task":"test"}
```

Before retrying, find the task in `sotto task ls --json` and choose one of its
`environments`.

**`always-ask` approval for `test` in `dev` · process status 1**

```console
$ sotto task check test --env dev --json
{"environment":"dev","exit_code":null,"reason":"approval_required","status":"blocked","task":"test"}
```

When you see `approval_required`, check the approval mode with `sotto task show test`. A missing local grant can produce the same response as `always-ask`.

For `always-ask`, `sotto task run test --env dev --json` gives the same result
without prompting. `sotto task approve` refuses `always-ask` tasks. Other modes
require a current local approval.

Stop automation at this handoff. A person runs the command below in a local
interactive terminal without `--json`, reviews the prompt and decides whether
to approve. Use this first command only for a request without a session ID.

```sh
sotto task run test --env dev
```

For a request scoped by `sotto mcp --session <id>`, keep the same session ID.
Set `session_id` to that ID in the local terminal before running this command.

```sh
sotto task run test --env dev --session "$session_id"
```

If the result is `approval_unavailable`, check the task approval and session
before retrying with the same ID.

### Read JSON task results

Use `sotto task run <task> --env <environment> --json` for the execution outcome.
Both JSON commands require `--env` and share the five fields shown above. Check the Sotto
process status and use `reason` for automated decisions. A `locked` reason means
the developer needs to unlock the vault separately. Diagnostics go to stderr.
Argument parser errors can occur before JSON is available.

The JSON field `exit_code` reports the child program's exit code when available.
JSON execution discards child output.

### Interpret task execution outcomes

After preflight, inspect `status` to find out what happened. For example, this
approved `verify` task exceeded its one-second timeout. Sotto exited with status 1.

```console
$ sotto task run verify --env dev --json
{"environment":"dev","exit_code":null,"reason":"timed_out","status":"timed_out","task":"verify"}
```

In a second fixture, the approved executable existed but its interpreter was
missing. Sotto could not start the child and again exited with status 1.

```console
$ sotto task run verify --env dev --json
{"environment":"dev","exit_code":null,"reason":"could_not_start","status":"could_not_start","task":"verify"}
```

A child that exits with code 17 instead gives `status: failed` and `exit_code: 17`.
The Sotto process still exits with status 1. With `wait_failed`, the child started
but Sotto could not determine how it ended. Check for side effects before retrying.
The CLI reports `wait_failed` in both `status` and `reason`, with a null `exit_code`.

Ctrl+C during a CLI run can produce `cancelled`. This means the runner received
a cancellation request. The CLI exits with status 1 and reports `cancelled` in
both `status` and `reason`, with a null `exit_code`.

MCP suppresses the reply when it cancels an in-flight request. If the runner
recorded the cancellation, `sotto task history --source mcp --json` shows it.
These are selected fields from a synthetic run.

```json
{"task_name":"slow","environment":"dev","source":"mcp","status":"cancelled","exit_code":null}
```

For a wait failure, MCP returns `isError: true` and a `structuredContent` object
with `status: wait_failed`, a null `exit_code` and a summary. Task history also
uses `wait_failed` when the outcome is recorded.

Through MCP, pass the optional boolean `include_reason: true` to `run_task` to
receive a `reason` field on a result whose status is `error`. Existing callers
can omit the argument and receive the existing result shape. Task execution
outcomes such as `failed` and `timed_out` already have distinct status values.

### Read task history

Run `sotto task history --json` in a project checkout to read recent local runs.
For example, these two synthetic runs finished in the same millisecond.

```json
[
  {
    "id": 2,
    "finished_at_ms": 1704067200123,
    "task_name": "build",
    "environment": "dev",
    "status": "timed_out",
    "exit_code": null,
    "duration_ms": 1000,
    "source": "cli",
    "session_id": null
  },
  {
    "id": 1,
    "finished_at_ms": 1704067200123,
    "task_name": "test",
    "environment": "dev",
    "status": "completed",
    "exit_code": 0,
    "duration_ms": 100,
    "source": "mcp",
    "session_id": "123e4567-e89b-42d3-a456-426614174000"
  }
]
```

`finished_at_ms` counts milliseconds since the Unix epoch. Runs appear in order
of completion, newest first. When timestamps match, the higher record `id` comes
first. `duration_ms` is elapsed time in milliseconds. A null `exit_code` means no
child exit code was available. Check `status` for the outcome.

```sh
sotto task history test --json
sotto task history --source cli --json
sotto task history --source mcp --json
sotto task history --limit 5 --json
```

The first command selects the task named `test`. The next two select runs
launched from the CLI and through MCP respectively. Older records with a null
`source` match neither filter. `session_id` identifies the pinned session and
is null for unpinned runs and older records without session metadata.

Filters apply before the limit. By default, the command returns up to 20 runs.
`--limit` accepts 1 to 1,000. With six matching runs, the last command returns
the five most recent and omits the oldest. No matches produce `[]` in JSON.

## Generate a template for one service

Suppose staging contains `WEB_PORT`, `WEB_ORIGIN` and `WORKER_QUEUE`. In an unlocked
project, use a new file for the web service because the shell truncates an existing
file even if Sotto fails.

```sh
sotto env template --env staging --prefix WEB_ > .env.web.example
```

Sotto writes the matching names in alphabetical order without reading their values.

```dotenv
WEB_ORIGIN=
WEB_PORT=
```

The prefix is literal and case-sensitive. Only matching names must be valid dotenv
keys. An empty prefix is an error, but a prefix that matches nothing succeeds with
an empty file. If your service requires at least one name, check both the exit
status and the file size before using the template.

## Check a template with a machine token

`sotto check` compares a dotenv template with your local environment. On a CI or
deployment runner that only has a machine token, add `--machine` to compare the template
with the token's environment:

```sh
sotto check --machine .env.example --json
sotto check --machine --stdin --json < .env.example
```

Set both `SOTTO_TOKEN` and `SOTTO_SERVER`. A saved login and the hosted default server are
never used. The token fixes the environment, so `--env` is rejected. Without `--machine`,
`sotto check` checks the local environment, even when `SOTTO_TOKEN` is set. Releases up to
and including 0.15.0 do not have `--machine`.

In GitHub Actions, [Sotto Check](https://github.com/getsotto/sotto-action/tree/v1.2.0/check) v1.2.0
uses CLI v0.16.0. It exposes only `missing-count` after a valid comparison. A positive count fails
the step. An operational error fails it without a count.

Read the report on stdout together with the exit status:

| Standard output | Exit status | Meaning |
| --- | --- | --- |
| `{"missing":[]}` | 0 | Every required name is present. |
| `{"missing":["API_KEY"]}` | 1 | The listed names are missing. |
| Empty | Not 0 | The comparison did not happen. |

A rejected token or a malformed template also exits with 1, so treat a run as missing
configuration only when stdout holds a report. The diagnostic goes to stderr.

Only names are compared. Secret values are not decrypted, extra entries are ignored, and a
passing check says nothing about whether a value is correct or current. A token close to
expiry prints a warning on stderr without changing the exit status.

## Read Sotto Access workflow records

Specify the Sotto organisation ID on every Access command. The CLI discovers the registered Access
origin from your configured Sotto issuer. Use `--server https://sotto.example.org` after
`sotto access` to select a different issuer. Each invocation opens browser consent for a
short-lived read-only token. The token stays in memory for that invocation. These commands do
not require a local vault.

```sh
sotto access --org team-a environments
sotto access --org team-a my-requests --json
sotto access --org team-b my-requests --completed
sotto access --org team-b reviews --awaiting-grant
sotto access --org team-a show 8b0af01f-a026-46cf-a6c1-38353bd93fb0
```

With `--json`, lists return `items` and `nextCursor`. Environment fields are `id` and `label`.
My requests includes `id`, `label`, `environment`, `state` and `submittedAt`. Reviews includes
`id`, `label`, `requester`, `submittedAt` and nullable `approvedAt` in each item, plus the
page-level `reviewAllowed` flag. `show` returns `id`, `organisation`, `environment`, `label`,
`state` and `link`. Reasons and decline notes are excluded from CLI output.
Copy a non-null cursor into the same list command with `--cursor`, even when `items` is empty.

Exit status 0 denotes success, including an empty page. Invalid input such as a non-HTTPS
issuer origin uses 1. Command syntax errors use 2, and a missing or inaccessible request uses 3.
Transport failure, expired authorisation, permission denial or an unsupported deployment use 5.
Rate limiting uses 7. Diagnostics go to stderr. If the browser does not open, open the local
consent file listed on stderr while the CLI is waiting.
If discovery is unavailable, open Sotto in your browser and launch Access from the organisation
page where configured. If the API version is unavailable, the CLI prints the registered Access
catalogue link.

## Take Sotto Access workflow actions interactively

Use the exact environment ID from `sotto access --org team-a environments` to submit a
request. Use the request ID from `my-requests` or `reviews` to withdraw, approve or decline.
Action commands require a terminal and a deployment that enables workflow actions.
The CLI reads the current record with read consent and asks you to confirm the organisation,
environment, request and action. Confirming opens separate browser consent for write access.
Enter any reason or decline note at the terminal prompt.

```bash
sotto access --org team-a request <environment-id>
sotto access --org team-a withdraw <request-id>
sotto access --org team-a approve <request-id>
sotto access --org team-a decline <request-id>
```

Approval records the decision. An environment key holder grants access separately in Sotto.
If Access reports that the request changed, refresh it before deciding again. If a response is
lost, the CLI retries with the same operation identifier and payload. If the result remains
uncertain or the CLI is interrupted, check the request history or My requests in Access before
trying again.
