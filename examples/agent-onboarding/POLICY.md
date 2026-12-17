# Check task policy in CI

From a Sotto project, run `sotto task policy` to check every declaration in
`sotto.tasks.toml` against a required `sotto.policy.toml` at the project root.
The check needs no unlocked vault, task approvals or installed task executables.
It reads declarations without running project code.

For a required CI check, use a trusted Sotto binary and keep the baseline
policy outside the proposed changes. For example, take it from a protected
base revision and run this command from the project directory.

```sh
sotto task policy --policy "$RUNNER_TEMP/baseline.toml" --json
```

An explicit path selects a single policy for this check. Relative paths start
at the invocation directory. A missing, malformed or unsupported policy fails
the check. Use a regular file, since symbolic links are rejected. Protect the
workflow and the baseline through review. A contributor who controls both a
task and its policy can loosen the rules in the same change.

## Write a policy

The [worker policy](worker.policy.toml) used by the automated rehearsal
permits short tasks in `dev` with a disposable home, no selected secrets and
no inherited environment.
It allows the default persistent approval mode for this synthetic example.
For a project that requires fresh consent, set `allowed_approvals = ["always-ask"]`.

Use `version = 1` and at least one of the following rules. Omitted rules
impose no restriction. Unknown fields fail validation.

| Rule | What the check requires |
| --- | --- |
| `allowed_environments` | Every declared environment must appear in this list. |
| `allowed_secrets` | Every selected secret name must match exactly. An empty list requires an explicit empty selection. |
| `allowed_approvals` | The effective mode must be listed. Choices are `persistent`, `once`, `session` and `always-ask`. |
| `allow_inherit_environment` | Set to `false` to require a cleared parent environment. This is separate from selecting vault secrets. |
| `max_timeout_seconds` | The task timeout must be at most this many seconds, from 1 to 3600. An omitted task timeout counts as 600 seconds. |
| `require_ephemeral_home` | Set to `true` to require `ephemeral_home = true` in every task’s permissions. |

Version 1 **task manifests** select all secrets, inherit the parent environment
and use persistent approval. They fail any `allowed_secrets` rule and cannot satisfy `require_ephemeral_home = true`. The rehearsal
first checks the original version 1 example, then checks a version 2 declaration
with the following permissions.

```toml
[task.permissions]
secrets = []
ephemeral_home = true
```

The runner supplies fresh home, cache, configuration and temporary paths for
each invocation. The working directory stays in place. Project files and
services remain accessible to trusted tasks. See the [cleanup and approval
guidance](../../skills/sotto-agent-tasks/SKILL.md#use-a-disposable-task-home).

## Roll out disposable homes

Upgrade the CLI on developer machines, CI runners and workers and restart
long-running MCP servers before committing either new key. Check that
`sotto task validate` and `sotto task policy` pass in a disposable checkout
using the proposed files. Review changed tasks before granting fresh approvals.

Older readers that reject unknown fields can refuse the entire task manifest
when just one task declares `ephemeral_home`, even if it is `false`. This
also affects discovery and launches of unchanged tasks. Older policy readers
likewise reject `require_ephemeral_home`. Omit unused keys in mixed fleets.

To roll back, pause launches, restore the previous manifest and policy
together, then downgrade the binaries and restart the servers. Check the
protected CI baseline too. Removing these settings loses the disposable
home guarantee. Leave affected tasks disabled if that guarantee is required.

## Read the result

A passing check exits zero. A violation exits non-zero and lists each task
and failed rule in declaration order. With `--json`, stdout contains one
report, for example when a task exceeds the timeout limit.

```json
{"version":1,"passed":false,"violations":[{"task":"check-fixture","rule":"max_timeout_seconds"}]}
```

Invalid input leaves stdout empty and prints a diagnostic on stderr.
Check the exit status even when saving the report. Passing a policy check
grants no approval and cannot constrain what an approved program does.

## Enforce a project policy locally

Place `sotto.policy.toml` beside `sotto.tasks.toml` to apply the rules whenever
Sotto loads the manifest. A violation in any task blocks the whole manifest,
including task discovery, approval, validation, new execution sessions and MCP
startup. Run `sotto task policy --json` to see every violation. A policy selected
with `--policy` affects that check alone.

An open MCP server reads the current policy on task discovery and before
launch. A blocked launch reports `manifest_unavailable` when the caller
requests a reason. Correcting a policy restores access to otherwise valid
approvals. Existing approvals and sessions can still be revoked while the
policy is invalid. Changing policy does not stop a process already running.

Projects without this file retain their existing behaviour. Removing the
file disables local policy enforcement. Use a protected CI baseline to catch
changes that relax the project's rules. Local policy does not replace
organisation controls on remote delegation.
