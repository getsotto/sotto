# Local agent task workflows

Sotto can expose project-declared tasks to a local coding agent through an MCP server over
standard input and output. The agent can discover task names and request an approved task to run;
it cannot provide a command, arguments, secret names, or secret values. This guide covers the
current CLI behaviour. The commands must be available in your installed Sotto release; check
`sotto --help` if a command is missing.

Try the [disposable reference project](examples/agent-onboarding/README.md) with synthetic
data in a separate OS user or disposable VM before connecting a project with real credentials.
Sotto shares OS keychain credentials across data directories within the same credential store. The reusable
[Sotto agent skill](skills/sotto-agent-tasks/SKILL.md) guides task discovery and execution.

For text evaluations in an isolated sandbox, see the [local model broker](MODEL-BROKER.md).

## Security boundary

Task approval is permission to run the current project code with plaintext secrets from one chosen
Sotto environment. A task can read those secrets and can send, print, transform, or otherwise
disclose them. Sotto does not sandbox a task. Approve only project code and dependencies you trust,
and do not approve an untrusted checkout.

Sotto stores approvals in local user data outside the project checkout. An approval is specific to
the project, task declaration, resolved executable, and one environment. Editing execution-relevant
task fields or resolving the executable to a different path requires approval again. The checked-in
task file declares what can be requested; it does not itself grant access to secrets.

The task process receives the selected environment's secrets as environment variables. Sotto
discards task stdout and stderr and returns a generated task result, but this is not secret
redaction: project code can disclose secrets through other means. The task file and approval
database should never contain secret values.

## Declare a task

If this directory is not already a Sotto project, run `sotto init` first. Create
`sotto.tasks.toml` at the project root. This example makes the project's existing `npm test`
script available in the `dev` environment:

```toml
version = 1

[[task]]
name = "test"
description = "Run the project test suite"
executable = "npm"
args = ["test"]
environments = ["dev"]
timeout_seconds = 600
```

The file is TOML with `version = 1` and one or more `[[task]]` entries. Each task has a unique
lowercase name, description, fixed executable, ordered `args` array, and one or more allowed
`environments`. An optional `working_directory` may be absolute or relative to the Sotto project
root; the default is the project root. An optional `timeout_seconds` must be between 1 and 3600; if
omitted, the task may run for up to 600 seconds.
Unknown fields and invalid declarations fail validation. Keep commands and arguments visible in
code review; do not put secrets in this file.

Version 1 passes all secrets and inherits the parent environment. To limit access, change the file to `version = 2` and add a `[task.permissions]` table to each task. Use actual secret names, never values. These names are visible in the checkout. Use `secrets = []` for no secrets. Missing or unusable selections block execution. The vault must still be unlocked.

```toml
[task.permissions]
secrets = ["TEST_DATABASE_URL"]
inherit_environment = false
```

Version 2 clears inherited variables by default. Check that the program can run without your usual `PATH` and home directory settings. Set `inherit_environment = true` only if you trust the task with other parent variables, which may contain credentials. Sotto removes its own credential variables in both versions. Review and approve again after changing permissions.

Validate the declaration before approving it:

```sh
sotto task validate
```

List declared tasks in the project:

```sh
sotto task ls
sotto task ls --json
```

The JSON array is sorted by task name. Each item has a task `name`, a `description`, and allowed `environments` in declaration order. See [CLI scripting](CLI-SCRIPTING.md#task-discovery-json) for the command and output example.

## Approve and run from the CLI

In version 2, set `approval` in `[task.permissions]`. The default `persistent` keeps the version 1 behaviour. With `once`, checks and failed secret preparation leave the approval intact. A single run claims it before launch, even if the child fails to start. With `session`, unlock before approving. Locking the vault or letting the session expire ends the session and invalidates its approvals. Running `sotto unlock` again during a valid session leaves its expiry and approvals unchanged. If you have a legacy session, run `sotto lock` and then `sotto unlock` before approving. Stored records can remain visible after expiry.

With `always-ask`, run the task in an interactive terminal using `sotto task run` without `--json`. Review the command each time. This mode stores no approval and blocks MCP and non-interactive runs. The following approval example applies to the other modes.

If an MCP request scoped by `sotto mcp --session <id>` needs interactive approval, use the same ID when handing off. Run `sotto task run <task> --env <environment> --session <id>` in an interactive terminal without `--json`. Never omit the ID. If the result is `approval_unavailable`, check the task approval and session before retrying with that same ID.

Approval is a local, interactive action. Sotto displays the project identity, resolved executable,
each argument, working directory, environment and timeout, then asks for confirmation. Read that
display and the trust warning before accepting:

```sh
sotto unlock
sotto task approve test --env dev
```

Run the named task in the same unlock session. If the session has ended, unlock again and renew any session approval before running.

```sh
sotto task run test --env dev
```

The selected environment must be listed by the task. The CLI prints a generated status and summary;
it does not forward the child process output. A non-zero exit, timeout, cancellation, or launch
failure is reported as a task failure.

Review and revoke local approvals from the project directory:

```sh
sotto task approvals
sotto task approvals --env dev
sotto task approvals --json
sotto task approvals --json --env staging
sotto task revoke test --env dev
```

`--json` prints one array of stored approval records with `task` and `environment` fields,
or `[]` when there are no matching records. Without `--env`, it lists all stored environments
for this project, not just the configured default. Stdout contains only JSON; diagnostics
remain on stderr. Records are scoped to the project ID and canonical project root and ordered
by task name, then environment. They are not a guarantee that a task can currently run.

In this example, the project has three stored approvals across two environments.

```sh
sotto task approvals --json
```

```json
[
  {"environment": "production", "task": "deploy"},
  {"environment": "staging", "task": "deploy"},
  {"environment": "staging", "task": "deploy-preview"}
]
```

Filtering by staging returns both tasks approved for that environment.

```sh
sotto task approvals --json --env staging
```

```json
[
  {"environment": "staging", "task": "deploy"},
  {"environment": "staging", "task": "deploy-preview"}
]
```

Revoking an approval prevents further CLI or MCP runs for that task/environment until it is
approved again. Changing the task declaration or resolved executable also makes the old approval
unusable.

## Connect an MCP host

Check that `sotto task --help` and `sotto mcp --help` work in a terminal.
Use the absolute path to the Sotto binary, the absolute project root and local stdio.
The server must run on the machine that holds the Sotto store. When testing the disposable
example, give the server the same absolute `SOTTO_DATA_DIR` as the setup terminal.
With a normal default store, omit the `SOTTO_DATA_DIR` override.

Keep configuration local and review it before granting host or workspace trust. Host
trust and host tool confirmations are separate from Sotto's task approvals. Use ordinary
host permission settings and keep passwords, tokens and secret values out of the config.

### Codex CLI

Put this entry in the project’s `.codex/config.toml` after reviewing the project and
trusting it in Codex. Replace the three paths with your own. Start or restart Codex
in the project root and use `/mcp` to check the connection.

```toml
[mcp_servers.sotto]
command = "/absolute/path/to/sotto"
args = ["mcp"]
cwd = "/absolute/path/to/project"

[mcp_servers.sotto.env]
SOTTO_DATA_DIR = "/absolute/path/to/disposable-data"
```

See the [Codex configuration reference](https://developers.openai.com/codex/config-reference)
for the stdio fields and the [Codex MCP guide](https://developers.openai.com/codex/mcp)
for configuration and discovery.

### Claude Code

From the project root, add a local-scoped server and restart the session there.
Local scope uses the project directory as the server's working directory. Use `/mcp`
in the session to check the connection.

```sh
claude mcp add --scope local --transport stdio sotto --env "SOTTO_DATA_DIR=/absolute/path/to/disposable-data" -- "/absolute/path/to/sotto" mcp
```

For the default store, omit the `--env` option and its argument. To remove the
demo entry, run `claude mcp remove sotto --scope local` from the demo project.
See the [Claude Code MCP guide](https://code.claude.com/docs/en/mcp).

### VS Code

Open the Sotto project root as a local, single-folder workspace. Add the entry to
`.vscode/mcp.json`, replacing the executable and data paths. Use **MCP: List Servers**
to start or restart the server and check its status.

```json
{
  "servers": {
    "sotto": {
      "type": "stdio",
      "command": "/absolute/path/to/sotto",
      "args": ["mcp"],
      "cwd": "${workspaceFolder}",
      "env": {
        "SOTTO_DATA_DIR": "/absolute/path/to/disposable-data"
      }
    }
  }
}
```

For the default store, omit the `env` object. In JSON, escape Windows backslashes
as `\\`, or use forward slashes in paths. See the
[VS Code MCP configuration reference](https://code.visualstudio.com/docs/agents/reference/mcp-configuration)
and [server management guide](https://code.visualstudio.com/docs/agents/run/manage-mcp-servers).

### Check discovery and use the skill

Ask the agent to list the Sotto tasks. Run `sotto unlock` in a separate terminal with
the same local store before requesting an approved task. The server does not read a
password from its MCP input stream. Discovery works while locked. Execution fails with
unlock guidance if the session is locked or expires.

To use the [skill](skills/sotto-agent-tasks/SKILL.md), copy its directory into
`.agents/skills/` at the Codex project root or `.claude/skills/` at the Claude Code
project root and start a fresh session. With another host, load `SKILL.md` as task
instructions if the host supports that. The skill assumes MCP is already connected.
For example, ask it to list the tasks, then ask it to run `check-fixture` in `dev`
if you are working through the synthetic example.

Sotto exposes only two tools:

- `list_tasks` returns declared task names, descriptions and allowed environments. It does not
  reveal approval state, secret names or values.
- `run_task` accepts a declared `task` and an allowed `environment`. It accepts no command,
  arguments or secret values. A successful response contains `task`, `environment`, `status`,
  `exit_code` and a Sotto-generated `summary`; child output is discarded.
  If the tool schema lists the optional boolean `include_reason`, pass `true` to receive
  a stable `reason` code with `status: "error"`. For example, `approval_required` means
  the task needs local approval or interactive confirmation. `environment_not_allowed`
  means the task declaration disallows that environment.
  Omitting the option preserves the default result fields.

The server uses stdin and stdout for MCP protocol messages. Do not wrap it in a launcher that writes
ordinary output to stdout. Press Ctrl+C or stop the host to shut it down; active tasks are cancelled
and Sotto waits for them to stop before exiting.

## Troubleshooting

- **No Sotto project found:** run the command from the project directory or one of its
  subdirectories, and confirm `sotto init` created the project configuration.
- **Task file missing or invalid:** create or correct `sotto.tasks.toml`, then run
  `sotto task validate` or `sotto task ls`. Unknown fields, duplicate names, and unsupported file versions are
  rejected.
- **Inspect project declarations vs. approvals:** `sotto task ls` lists declared tasks in `sotto.tasks.toml`, while `sotto task approvals` lists which of those declarations have received local developer approval for specific environments.
- **Environment not allowed:** add the environment to that task's `environments` array, review
  the change, and approve the task/environment pair again.
- **No current approval:** for `always-ask`, use `sotto task run` without `--json`
  in an interactive terminal. For other modes, inspect the displayed command and run
  `sotto task approve <name> --env <environment>` in an interactive terminal. Changes to the declaration or resolved executable
  require another approval.
- **Vault locked or session expired:** run `sotto unlock` in a separate terminal and retry. MCP
  cannot prompt for the password on its protocol stream.
- **Approval command has no terminal:** run it directly in an interactive terminal; Sotto does not
  create an approval from a non-interactive command or MCP request.
- **Task timed out:** the default limit is 600 seconds and the maximum is 3600 seconds. Set
  `timeout_seconds` in the declaration if the task needs a different limit, then review and approve
  the changed declaration.
- **MCP host cannot find the project or executable:** set the host's working directory to the
  project root and ensure a bare executable name such as `npm` resolves on the host's `PATH`.

The CLI and its task runner are supported on the platforms listed for the current Sotto release.
The process runner terminates the process group on Unix. On Windows, it stops and waits for the
direct child; descendant cleanup is not guaranteed.
