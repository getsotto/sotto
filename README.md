[English](README.md) | [Español](README.es.md) | [Français](README.fr.md) | [Deutsch](README.de.md) | [Português (BR)](README.pt-BR.md)

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="web/public/mark-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="web/public/mark-light.svg">
    <img src="web/public/mark-dark.svg" alt="Sotto" width="64" height="64">
  </picture>
</p>

# Sotto

[Sotto](https://getsotto.co.uk/) is an open-source secret manager for developer teams.
Sync secrets with end-to-end encryption. Stop Slacking your `.env`.

> [!WARNING]
> Sotto is pre-1.0 and has **not** had a third-party cryptographic audit. It works end to end, but
> should not yet be trusted with critical production secrets. See [SECURITY.md](SECURITY.md).

Try the [Sotto CLI locally without an account](https://getsotto.co.uk/cli-secret-manager).
For a teammate who needs ongoing access, [share a development environment](https://getsotto.co.uk/share-env-files).
To send a single value, [create a one-time link](https://getsotto.co.uk/one-time-secret-links).

Sotto is built around one Rust crypto implementation shared by the native CLI and the browser
client through WebAssembly. The server stores and synchronises encrypted data without ever
receiving plaintext secrets or usable keys.

## Ways to run Sotto

You can run Sotto locally, on your own server or on Sotto Cloud. When you sync, the server
stores encrypted secret names and values alongside metadata such as account identities,
access grants and timestamps.

| Mode | What you get |
| --- | --- |
| Local | The CLI and an encrypted vault on your own machine. No account and no server. |
| Self-hosted | The same Apache-2.0 server on infrastructure you operate. It applies no plan limits and no hosted-service checks; see [Self-hosting](#self-hosting). |
| Sotto Cloud | The server Sotto operates at [getsotto.co.uk](https://getsotto.co.uk), for when you would rather not run one. `sotto login` uses it by default. Plans and limits are on the [pricing page](https://getsotto.co.uk/#pricing), and service status is at [status.getsotto.co.uk](https://status.getsotto.co.uk). |

You can start locally and add a server later: after `sotto login`, `sotto push` uploads the active
environment as it stands.

## Current status

The end-to-end flow works: encrypt locally, sync ciphertext, decrypt on another device or in the
browser, and share a single secret via a one-time link. Teams work end to end too: organisations
with roles, per-member environment grants, key rotation on member removal, machine tokens for CI,
an organisation audit log, and an account reset for a lost Emergency Kit.

| Component | Available now |
| --- | --- |
| Crypto core | KDF, XChaCha20-Poly1305 AEAD + AAD, key wrapping, X25519 sealed-box grants, the environment vault hierarchy, data-key rewrap (rotation), share-link crypto, and key encoding - with native↔WASM golden vectors, codec fuzzing, and Kani proofs for envelope-header and key-symbol parsing |
| CLI | Local secrets (`init`, `set`, `get`, `ls`, `rm`, `import`, `export`, `run`), environments (`env ls/use/diff/copy`), an interactive dashboard, `login`/`push`/`pull` sync, new-device `setup`, `history` and `rollback`, one-time links (`share`, `shares ls/revoke`); teams: `org create/ls/invite/members/remove/plan/audit`, `grant`, `clone`, `rotate`, expiring machine `token create/ls/revoke` (with `SOTTO_TOKEN` mode for CI); `status`, `cloud status`, lost-kit `reset`, themes, and shell completions |
| Server | OAuth login + sessions, account + snapshot sync (versioned writes, ETag), orgs + memberships + roles, per-member vault-key grants, transactional key rotation, expiring machine tokens, secret history, an organisation audit log, opt-in organisation deletion with a recovery window, account reset, and one-time links. A Sotto Cloud deployment also enforces plan limits and can bill through Stripe |
| Web | A landing page and guides; the vault at `/app`, which unlocks in the browser to browse, search, reveal, and copy secrets, create one-time links, share an environment with a member, and rotate an environment key; a team panel with organisations, members, email invites, the plan, the audit log, and organisation deletion; the one-time link recipient page; and a Sotto Cloud account page at `/cloud` |

## Install

Prebuilt, signed binaries for macOS (Apple Silicon + Intel), Linux (x86_64 + ARM64), and
Windows x86_64:

```sh
curl -fsSL https://raw.githubusercontent.com/getsotto/sotto/main/install.sh | sh
```

```powershell
irm https://raw.githubusercontent.com/getsotto/sotto/main/install.ps1 | iex
```

The installer verifies the archive's SHA-256 checksum - and its Sigstore signature, when `cosign`
is installed - before installing (`~/.local/bin` on macOS/Linux, `%LOCALAPPDATA%\sotto\bin` on
Windows). Prefer to look first? Grab an archive from the
[releases page](https://github.com/getsotto/sotto/releases) and verify it manually per
[SECURITY.md](SECURITY.md), or build from source (see [Developing](#developing)).

The installers, the Homebrew formula and the GitHub Action all install published releases, while
this README follows the `main` branch, which can be ahead of the latest release. A command described
here may therefore not exist in your installed version yet; `sotto --help` lists the commands your
version supports.

See [COMPATIBILITY.md](COMPATIBILITY.md) for integration version requirements, platform claims,
and the evidence currently available for them.

To choose a release or install folder, see [installer options and examples](INSTALLING.md).

### Homebrew (preview)

The [Sotto tap](https://github.com/getsotto/homebrew-tap) provides another
installation route for macOS. The formula packages reviewed CLI releases and
requires macOS 15 or later. Apple Silicon is the primary platform; Intel is
best-effort and Homebrew Tier 3, with Homebrew planning to end Intel support
in or after September 2027. Check the tap's
[support and installation guidance](https://github.com/getsotto/homebrew-tap#readme)
and [release-readiness record](https://github.com/getsotto/homebrew-tap/blob/main/releases/READINESS.md)
before using it. Avoid this preview for critical production secrets.

Install and upgrade the formula with:

```sh
brew install getsotto/tap/sotto
```

```sh
brew update
brew upgrade getsotto/tap/sotto
```

If another `sotto` installation is on your `PATH`, inspect the resolved
executables and the Homebrew-managed binary before choosing which one to use:

```sh
which -a sotto
brew list --versions sotto
"$(brew --prefix)/bin/sotto" --version
```

To remove only the Homebrew formula, run:

```sh
brew uninstall getsotto/tap/sotto
```

Uninstalling the formula leaves project files, local Sotto data, Keychain
entries, and other `sotto` installations in place. Confirm the selected binary
and preserve your Emergency Kit before removing or switching an existing
installation.

### Shell completions

`sotto completions <shell>` prints a completion script to stdout. For example:

```sh
# bash
mkdir -p ~/.local/share/bash-completion/completions
sotto completions bash > ~/.local/share/bash-completion/completions/sotto

# zsh (add the directory to fpath in ~/.zshrc first)
mkdir -p ~/.zfunc
sotto completions zsh > ~/.zfunc/_sotto

# fish
mkdir -p ~/.config/fish/completions
sotto completions fish > ~/.config/fish/completions/sotto.fish
```

Release tarballs and zips also contain the matching `completions/sotto.*` files if you prefer to
copy them directly.

### GitHub Actions

[Sotto Setup](https://github.com/getsotto/sotto-action) verifies the checksum and Sigstore bundles
for the exact CLI release you select. Pin the Action and CLI separately. Pass Setup’s absolute
`binary-path` to each companion.

On pull requests, Tasks validates `sotto.tasks.toml` alongside `sotto.toml` at the repository root.
It needs no Sotto credentials and never runs or approves tasks.

```yaml
name: Validate tasks
on: pull_request
permissions:
  contents: read
jobs:
  tasks:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@11d5960a326750d5838078e36cf38b85af677262 # v4.4.0
        with:
          persist-credentials: false
      - uses: getsotto/sotto-action@v1.2.0
        id: setup
        with:
          sotto-version: v0.16.0
      - uses: getsotto/sotto-action/tasks@v1.2.0
        with:
          binary-path: ${{ steps.setup.outputs.binary-path }}
```

In a separate workflow, restrict the `production` environment to protected `main` and require
deployment approval. Set its `SOTTO_SERVER` variable to your HTTPS origin (`https://getsotto.co.uk`
for Sotto Cloud) and store the machine token in its `SOTTO_TOKEN` secret. Only Check receives these
credentials.

```yaml
name: Check deployment
on:
  push:
    branches: [main]
permissions:
  contents: read
jobs:
  deploy:
    environment: production
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@11d5960a326750d5838078e36cf38b85af677262 # v4.4.0
        with:
          persist-credentials: false
      - uses: getsotto/sotto-action@v1.2.0
        id: setup
        with:
          sotto-version: v0.16.0
      - uses: getsotto/sotto-action/check@v1.2.0
        with:
          binary-path: ${{ steps.setup.outputs.binary-path }}
          template: .env.example
        env:
          SOTTO_SERVER: ${{ vars.SOTTO_SERVER }}
          SOTTO_TOKEN: ${{ secrets.SOTTO_TOKEN }}
      - run: ./deploy.sh
```

Check requires CLI v0.16.0. It checks names in the token’s environment without validating or
exporting values. Missing names or a failed comparison stop `./deploy.sh`. Replace that command
with your deployment step. See the [Action guide](https://github.com/getsotto/sotto-action#readme)
for Windows and matrix examples.

To check that a value reaches the application,
[pass a test secret to Python without printing it](https://getsotto.co.uk/sotto-github-actions).

## Quick start

Want a runnable demo? [**sotto-example**](https://github.com/getsotto/sotto-example)
walks through local secret injection with a Python GIF and copyable steps, plus tiny examples
in JavaScript, TypeScript, Java, C#, PHP, Go, Rust, and C++. No account required; instructions cover
macOS, Linux, and Windows.

```sh
sotto init                   # create your identity + first project - SAVE the printed Emergency Kit
sotto set DATABASE_URL       # hidden prompt; encrypted locally before it ever touches disk
sotto import .env            # optional: pull in an existing file, still encrypted locally
sotto run -- npm start       # inject the environment's secrets into any command
sotto get DATABASE_URL -c    # copy a secret without printing it; clipboard clears after 45s when unchanged
sotto export --format dotenv --reveal   # print a .env; refuses a terminal without --reveal
```

`sotto init` creates `dev`, `staging` and `prod` environments and selects `dev`. Export writes
plaintext, so it needs `--reveal` on a terminal, just like `sotto get`; `--format` also takes
`shell` and `json`. Clipboard clearing is best-effort: replacing the clipboard protects the newer
content, while clipboard managers, suspension, or a terminated helper may retain a history copy.

`sotto run` starts the command with your current environment plus the selected environment's
secrets. A secret replaces an inherited variable of the same name, and unrelated variables are kept.
When that happens Sotto writes `warning: overriding inherited environment variable NAME` to stderr,
never the value. Only the command and its descendants see the secrets; your shell's environment is
unchanged afterwards. To use another environment, put `--env` before the `--` (see
[Environments](#environments); [Import a dotenv file](#import-a-dotenv-file) covers filling one).

Sotto runs the program directly, so it does not expand variables or interpret pipes and redirects in
its arguments. Your own shell still processes its syntax before Sotto starts: `sotto run -- echo "$EXAMPLE"`
prints the parent shell's value of `EXAMPLE`, not the injected one. To expand a variable inside the
child, run a shell as the command and quote the script with single quotes (POSIX shells). In this
synthetic example, suppose `EXAMPLE` is stored in Sotto with the value `demo-only`:

```sh
sotto run -- sh -c 'echo "$EXAMPLE"'
```

Everything so far stays on your machine. To sync another device, work with a team or run CI, log
in to a server:

```sh
sotto login                  # Sotto Cloud by default; --server <url> for your own server
sotto push                   # upload the active environment's ciphertext
sotto share DATABASE_URL     # a one-time link whose key never reaches the server
```

`sotto login` opens a browser to sign in with GitHub. It uses Sotto Cloud at
[getsotto.co.uk](https://getsotto.co.uk) unless you pass `--server <url>` (see
[Self-hosting](#self-hosting) to run your own), and later commands reuse the server you chose.
The web vault at `/app` decrypts your secrets in your browser. Your decryption keys stay on
your devices.

To browse secrets interactively, see the [dashboard guide](#interactive-dashboard).
To store a whole file as one secret, see [File-backed secrets](#file-backed-secrets).

If the browser does not open or sign-in times out, see [Troubleshooting login](#troubleshooting-login).

### Troubleshooting login

`sotto login` starts a short-lived listener on `127.0.0.1` (the loopback address) on an available
port, opens your browser to sign in, and waits for the browser to return to that listener.

- **The browser does not open.** Open the URL that this `sotto login` run printed after
  "If it doesn't open, visit:" in a browser on the same machine. Leave the command running, because
  it is waiting for the sign-in to finish.
- **Use the same machine.** The browser must be able to reach the listener on the loopback address.
  Opening the URL on a different machine or a phone does not complete the normal flow. A remote SSH
  or container session is not guaranteed to work like a local desktop session, so log in from a
  local terminal where you can.
- **The wait times out.** The command waits five minutes for the browser to return. After that, run
  `sotto login` again and use the newly printed URL. Each attempt starts a fresh listener with fresh
  state, so an old URL or callback link will not work.

Do not expose the loopback listener publicly. To sign in to your own server, pass the same
`--server <url>` as before; see [Self-hosting](#self-hosting).

## Agent workflows

Local coding agents can discover and run project-declared tasks through Sotto's local MCP server.
Read the [agent task guide](AGENT-WORKFLOWS.md) for setup, approval, and the security boundary.

After revoking approval, [use MCP Inspector to check that a listed task can no longer run](https://getsotto.co.uk/sotto-mcp-setup).

## Using Sotto

### Another device

```sh
sotto login                  # same account as the first machine
sotto setup                  # unpack the Emergency Kit onto this device
sotto pull                   # download the ciphertext you already pushed
```

You need the Emergency Kit printed by `sotto init`; without it, a new device cannot decrypt the vault.

If you lose the Emergency Kit, `sotto reset` gives your account fresh keys. It is a reset, not a
recovery: everything encrypted under the old keys becomes permanently unreadable, and organisation
admins must grant your shared environments again. If a device can still unlock the vault, export
what you need from it first.

### Environments

Use `--env` to select an environment for one command without changing the project's default:

```sh
sotto run --env staging -- npm test
sotto ls --env staging
```

`--env` lasts for that command only; `sotto env use` changes the default saved in the project's
`sotto.toml` (see [Project configuration](#project-configuration)).

List environments, switch the default, compare two, or preview a copy between them:

```sh
sotto env ls                          # list environments; the active one is marked
sotto env use staging                 # switch the project's active environment
sotto env diff dev staging            # compare keys; values stay hidden without --reveal
sotto env copy dev staging            # preview additions and updates without writing
sotto env copy dev staging --confirm  # apply the copy; never delete destination keys
```

`env diff` marks each key `=` (same value), `!` (different values), `<` (only in the first
environment) or `>` (only in the second). Without `--confirm`, copying is a dry-run. A confirmed
copy adds and updates secrets but leaves keys that exist only in the destination untouched.

Use the same `--only` filter for the preview and the confirmed copy.
See how to [copy one variable from dev to staging](https://getsotto.co.uk/compare-and-copy-environments)
without replacing the staging database URL.

For scripts, use JSON instead of reading the listing's active marker:

```sh
sotto env ls --json
```

Illustrative output for a project with two local environments:

```json
[{"active":true,"name":"dev"},{"active":false,"name":"staging"}]
```

Each object has an environment `name` and an `active` flag. An empty list is `[]`.
To select staging for this command only:

```sh
sotto --env staging env ls --json
```

Here, `active` marks staging instead of dev. This does not save a new default;
use `sotto env use` for that, as described above. If the selected name is absent
from the local list, every flag is false. The flag compares names; it does not
prove access to an environment or successful decryption.

This reads the configured project's local environment metadata without unlocking
the vault or contacting the server. Unlike `sotto ls --json`, it lists environments,
not secret names. Stdout contains the JSON result; diagnostics go to stderr.

### Project configuration

`sotto init` and `sotto clone` write a `sotto.toml` in the current directory. It binds that
directory to a local project and a default environment. This illustrative example uses made-up
identifiers:

```toml
project_id = "11111111-1111-1111-1111-111111111111"
project = "acme-api"
environment = "dev"
org_id = "22222222-2222-2222-2222-222222222222"
```

- `project_id` (required): the project's stable id.
- `project` (required): the project's human-readable name.
- `environment` (required): the default environment for commands run under this directory.
- `org_id` (optional): the organisation that owns the project. Leave it out for a personal project.

The file holds project metadata, not secret values, and is meant to be committed. It is not a
vault and does not grant access to any secrets: a teammate who checks it out still needs their own
grant. Writing a file with invented ids does not create a project. Run `sotto init` to create one,
or follow [Work with a team](#work-with-a-team) to clone a shared environment.

Commands look for `sotto.toml` in the current directory, then in each parent directory, and use
the nearest one they find, as `git` does with `.git`. In a nested project, the inner file wins:

```text
monorepo/
├── sotto.toml            # project "platform"
├── tools/                # commands here use "platform"
└── services/
    └── billing/
        ├── sotto.toml    # project "billing"
        └── src/          # commands here use "billing"
```

If the nearest `sotto.toml` is malformed or unreadable, the command fails with an error naming
that file. It does not fall back to a parent project.

`sotto env use staging` saves `staging` as the `environment` in the discovered `sotto.toml`, so it
applies to later commands too. A per-command `--env staging` reads that environment for one command
and leaves the file unchanged. See [Environments](#environments).

`sotto.toml` belongs to a project directory. Separately, the Sotto data directory holds the global
`config.toml`, with machine-wide settings such as the server saved by `sotto login` and your
theme, and the encrypted `store.db` that holds your vault. Neither belongs in a repository. See
[Environment variables](#environment-variables) for `SOTTO_DATA_DIR`, and
[Output themes](#output-themes) for each platform's default location.

### List secret names

From a configured project with an unlocked local identity, list the selected
environment's secret names:

```sh
sotto ls
```

Example output for two synthetic names, sorted with one name per line:

```text
API_URL
REGION
```

For scripts, use JSON. To select a different environment for just this command:

```sh
sotto ls --json
sotto --env staging ls --json
```

Example JSON output for the same names:

```json
["API_URL","REGION"]
```

An empty environment prints no name lines, or `[]` with JSON. Removed secrets are
omitted. This lists names only, not values or version numbers. `sotto env ls` lists
environments instead; `sotto export` includes plaintext values.

Listing reads the local store. It does not contact the server or pull newer changes.
See [syncing another device](#another-device) if you need to update the local copy.

### Generate and check an environment template

In a configured project with an unlocked local identity, suppose `staging` has
`API_URL` and `REGION`, while `dev` has only `API_URL`. Starting with a new
`.env.example` file, generate a blank template from `staging`:

```sh
sotto env template --env staging > .env.example
```

The generated file contains names with blank assignments, without stored values:

```dotenv
API_URL=
REGION=
```

Check which names are missing from `dev`:

```sh
sotto check .env.example --env dev --json
```

JSON on stdout:

```json
{"missing":["REGION"]}
```

The check exits with status `1` and reports `error: missing required names` on
stderr. Add `REGION` to `dev` using the hidden value prompt, then recheck:

```sh
sotto set REGION --env dev
sotto check .env.example --env dev --json
```

The recheck prints this JSON on stdout and exits with status `0`:

```json
{"missing":[]}
```

Blank assignments such as `REGION=` still require the name to exist. The check
does not compare values, and extra local names are allowed. Checking reads the
local store without changing the template or stored values. The `--env` override
applies only to that command and leaves the selected environment in `sotto.toml`
unchanged.

### Import a dotenv file

`sotto import` reads a dotenv file and sets each assignment in one environment, encrypting every
value locally. It writes to the active environment unless you name another with `--env`:

```sh
sotto import .env                         # into the active environment
sotto import --env staging .env.staging   # into staging; the default environment is unchanged
```

An import merges into what is already there. Suppose `staging` already holds `API_URL` and `REGION`,
and `.env.staging` contains:

```dotenv
API_URL=https://staging.example.test
FEATURE_FLAG=on
```

After importing it into `staging`:

- `API_URL` takes the value from the file, because an existing name is updated.
- `FEATURE_FLAG` is added, because a new name is created.
- `REGION` is kept, because a name that is missing from the file is never removed.

Import writes to your local store only. After `sotto login`, upload the result as a separate step:

```sh
sotto push --env staging
```

The dotenv file is only read: import does not change, consume or delete it, so protect or remove it
yourself if it holds real values. A file that does not parse changes nothing, but a failure while
writing does not undo the assignments already stored, so check `sotto ls --env staging` after an
interrupted import.

See [which versions change when you import the same file twice](https://getsotto.co.uk/import-dotenv-into-sotto).

To get an earlier value back, see [Restore an earlier secret version](#restore-an-earlier-secret-version).
That history comes from the server, so it only helps for values you had already pushed. Run
`sotto import --help` for the quoting and literal-value rules instead of repeating them here.

### File-backed secrets

A secret value is bytes, not only text, so you can keep a whole file (a certificate, a key file or
a small binary) as one secret. You need an initialised project and an unlocked local vault. This
POSIX-shell example uses a synthetic file and checks the round-trip byte for byte without printing
the value:

```sh
printf 'synthetic-demo-bytes\001\377\n' > example-input.bin   # a made-up file, not a real secret
sotto set EXAMPLE_FILE --stdin < example-input.bin
sotto get EXAMPLE_FILE > example-output.bin                   # redirected, so nothing is printed
cmp example-input.bin example-output.bin && echo "round-trip OK"
rm example-input.bin example-output.bin
```

`--stdin` reads until end of file and keeps every byte: nothing is trimmed, including a trailing
newline. The whole input becomes one secret value; it is not parsed as dotenv, so use
[`sotto import`](#import-a-dotenv-file) for a file of assignments. When the output of `sotto get` is
redirected or piped, it writes the stored bytes exactly and does not add a newline. The output file
holds plaintext, so delete it when you are done and never commit it, even as a test fixture.

Only `set --stdin` and redirected `get` handle arbitrary bytes. Commands that treat secrets as text
need valid UTF-8:

- `sotto run` and plaintext `sotto export`, in every `--format`, read every entry in the selected
  environment. One value that is not valid UTF-8 stops the whole command with an error; the value is
  not skipped and is not converted to Base64.
- `sotto get NAME --copy` also needs valid UTF-8. Use redirected `get` to retrieve arbitrary bytes.

Keep binary values in a separate environment if you also inject that environment with `sotto run`.
This plaintext file retrieval is not a backup: for an encrypted copy of your account, use the
encrypted export on the Sotto Cloud account page at `/cloud`, and see
[Restore an earlier secret version](#restore-an-earlier-secret-version) for history.

### Remove a secret

To remove an obsolete secret from `staging` without changing your default environment:

```sh
sotto --env staging rm DEMO_OBSOLETE_KEY
sotto --env staging push
sotto --env staging pull
```

`sotto rm` removes the secret from the selected environment in your local vault.
`sotto push` synchronises the removal with the server after `sotto login`; run
`sotto pull` for that same environment on another device to receive the removal.
Run the final command on the other device, not the device that made the change.

In an interactive terminal, `sotto rm` without a name opens the secret picker.
Removal then asks for confirmation, with No as the default; cancelling or declining
does not remove anything. `--yes` (or `-y`) skips confirmation but never skips
the picker when the name is omitted or a required unlock prompt.

Interactive prompts require stdin, stdout and stderr to be terminals, a non-dumb
`TERM`, and `CI` not being active. In non-interactive use, the name is required;
a named removal proceeds without confirmation even if `--yes` is absent.

Removed secrets disappear from ordinary reads and listings, but their version
history remains. This is not secure erasure and does not revoke a credential at
its external provider. Use `sotto history` and `sotto rollback` for recovery.

### Share a secret

`sotto share` encrypts one secret into a one-time link. The key sits after the `#` in the link,
which browsers omit from the HTTP request. The server stores the encrypted secret and tracks
expiry and views. You need `sotto login` to create a link. Recipients can open it without an
account. Opening the page does not use a view. The server counts a view before sending the
encrypted data. If the connection drops after that, the recipient can lose the last view
without receiving the data.

```sh
sotto share DATABASE_URL                           # choose view and lifetime limits in an interactive terminal
sotto share DATABASE_URL --views 3 --expire 3600   # skip both limit prompts
sotto share DATABASE_URL --passphrase              # also require a passphrase; send it separately
```

In an interactive terminal, each omitted share limit opens its own menu. The view menu offers
1, 2, 3, 5 or 10 views and a custom value; the lifetime menu offers no expiry, 1 hour, 1 day,
7 days, 30 days or a custom number of seconds. Custom values must be 1-100 views or
1-2592000 seconds. Supplying `DATABASE_URL` skips secret selection only: `--views` skips the view
menu and `--expire` skips the lifetime menu independently. Press Esc or Ctrl-C in any selection
menu to cancel without creating a share.

Non-interactive use requires an explicit secret name. When either limit flag is omitted there,
its existing default applies: one view and no expiry. To bypass all three selection menus in an
interactive terminal, supply the name and both limits, for example
`sotto share DATABASE_URL --views 3 --expire 3600`. Unlock and passphrase prompts may still apply.

A server can apply tighter limits to some accounts. When it refuses a request, the CLI prints the
server's reason and creates no link.

Use `sotto share --no-copy` to disable interactive copying, or `--copy` to request it explicitly.
These flags control the clipboard only; `--no-copy` does not skip the share limit menus.

A link stops working when its views run out, when it expires, or when you revoke it. Revoking stops
the server handing out the ciphertext; it does not erase it from the server:

```sh
sotto shares ls              # your 100 most recent links: views used, expiry, revocation
sotto shares ls --json
sotto shares revoke <token>  # the token is the part of the link between /s/ and #
```

`sotto shares ls` never shows the ciphertext or the key in the link.

Note the plural: `sotto share` creates a link, and `sotto shares` manages the links you created.
Both talk to the configured server, so they need `sotto login`; the local vault does not need to be
unlocked. A listing looks like this (synthetic token, illustrative values):

```text
active free links: 1
3f9a1c0e7b2d4a6f8e1c3b5d7a9f0e2c  class=free  views=1/3  expires 2026-11-01 12:00:00+00
```

Pass the first column to `sotto shares revoke`. It is the public token, not the whole link: for
`https://getsotto.co.uk/s/3f9a1c0e7b2d4a6f8e1c3b5d7a9f0e2c#...`, pass only `3f9a1c0e7b2d4a6f8e1c3b5d7a9f0e2c` and never anything after
the `#`. Listing reads metadata only. It does not open a link or use up a view, and it cannot
rebuild a link for you, because the key after the `#` never reached the server.

`sotto shares ls --json` prints an object rather than a bare array: `active_free_count` and `links`,
where each link has `token`, `share_class`, `max_views`, `view_count`, `expires_at`, `revoked_at`
and `created_at`. The server returns only your 100 most recent links, so this is not a complete
history.

Revoking stops future retrievals through the link. It cannot undo a retrieval that has already
happened, so if the recipient may already have revealed the secret, change it at its source.

A recipient needs no Sotto account, only the complete link, including the part after `#`. If you
created the link with `--passphrase`, send the passphrase by a different route from the link.
Opening the page does not fetch the secret. The page fetches the encrypted payload only when the
recipient chooses `Reveal secret`, and that fetch can use one of the link's views before decryption
succeeds, so a missing or wrong passphrase may still cost a view.

If the passphrase is missing or wrong, the recipient can correct it and choose `Reveal secret`
again on the same page. The page keeps the payload it already fetched and retries decryption
locally, without another retrieval. This works only for the current page session: reloading,
closing or leaving the page discards the payload, and if the link then no longer works, ask the
sender for a fresh link. It does not cover every failure, such as a network or server error, or a
link that has run out of views, expired or been revoked.

After a successful reveal the page shows the secret and a `Copy secret` button. If the browser
refuses clipboard access, the page says so, and the recipient can select the displayed value and
copy it manually. Viewing or copying does not erase your secret or the ciphertext held by the
server.

### Work with a team

Teams share environments through an organisation. Each grant gives one member a copy of the
environment key sealed to their public key. The server checks roles and grants on every request
without reading secret values.

An invitation can succeed before the server has the member's public key. If the member has never
synced, ask them to run `sotto init` in a new directory, save their Emergency Kit privately and
sign in to the same server with `sotto login`. Running `sotto push` while this personal project is
empty registers their public key and creates the project on the server. The owner can then run
`sotto grant` or retry it. See the [team handover example](https://getsotto.co.uk/share-env-files).

```sh
sotto org create acme                      # prints the org id
sotto init --org <org-id>                  # an org-owned project
sotto push                                 # create it on the server before sharing
sotto org invite <org-id> dev@example.com  # invite an existing Sotto user; prints their user id
sotto grant <user-id>                      # share the active environment; prints their clone command
```

The member then runs the printed command. This is not the same as **Another device**, which restores your own account on a second machine.
The member uses their own account on the same server: they run `sotto login` and `sotto unlock`,
then run the printed command in a directory that has no `sotto.toml` yet:

```sh
mkdir acme-api && cd acme-api
sotto clone <project-id> <env-id> --org <org-id>
```

Organisation membership and access to an environment are separate steps. `sotto org invite` makes
someone a member; `sotto grant <user-id>` gives them one environment. If you no longer have the user
id, `sotto org members <org-id>` lists it. `sotto clone` grants nothing by itself: it fetches the
member's existing grant, pulls that environment and writes `sotto.toml`. Without a grant it stops
with `you have not been granted this environment (ask an admin to share it)`, and an admin needs to
run `sotto grant` for them. Never hand a teammate your Emergency Kit; it unlocks your account, not
theirs.

Keep `--org` from the printed command, because it records the owning organisation so that later
pushes match the server. `--as <environment-name>` and `--name <project-label>` only set local
labels: by default the environment keeps its real name and the project is labelled `shared`.

To see who has access, remove someone, or rotate an environment's key yourself:

```sh
sotto org members <org-id>                 # members, roles and user ids
sotto org remove <org-id> <user-id>        # remove a member and rotate every environment they held
sotto rotate                               # rotate the active environment's key
```

Removing a member rotates the key of every environment they could access and revokes the machine
tokens they created in the organisation, naming each so you can recreate it. Rotation protects what
is written afterwards. Values the member has already seen stay exposed, so change them at their
source.

#### Legacy organisation entitlements

`sotto org plan <org-id>` reads the configured server's current entitlement view for that
organisation. You must be logged in (`sotto login`); the local vault does not need to be unlocked.
It prints the assigned tier, effective tier, stored trial end, and either member and
organisation-project limits or `limits: none (Team)`. These fields preserve compatibility with
existing organisation-tier records and deployments; they do not describe current Sotto Cloud
person-based pricing or a new Cloud trial offer.

Illustrative output from a legacy organisation-tier record:

```text
tier:      free
effective: free
trial:     ends 2026-07-16T09:00:00Z
limits:    3 members, 1 org project(s)
```

A self-hosted server applies no plan limits, so it reports the effective tier as `team`, whatever
tier and trial end the organisation has stored:

```text
tier:      free
effective: team
trial:     ends 2026-07-16T09:00:00Z
limits:    none (Team)
```

These examples show stored compatibility fields, not current Cloud offers. Real deployments may
show different stored tiers, trial dates, and limits.

#### Organisation audit log

Organisation owners and admins can inspect recent team activity with:

```sh
sotto org audit <org-id>
sotto org audit <org-id> --limit 20
```

Use the ID printed by `sotto org create <name>` or listed by `sotto org ls`. Results are newest first;
the default is 100 events, and the server clamps `--limit` to 1-500. The command shows one line per
event as `timestamp  action  actor`, with optional `target=...`, `env=...`, and `(detail)` fields. It
is a bounded activity/metadata view, not a way to retrieve secret values, and it does not provide
pagination or a complete historical archive.

This command retains the legacy organisation Team-entitlement gate. Self-hosted deployments skip
that plan gate, but the caller still needs the owner/admin role. If no events are available, the
command prints no rows and exits successfully.

### Machine tokens and CI

A machine token lets CI or a service read one environment without a password or Emergency Kit.
With `SOTTO_TOKEN` set, `sotto run` and `sotto export` fetch and decrypt that environment on each
run; set `SOTTO_SERVER` too, as the [GitHub Actions](#github-actions) example shows.

Machine tokens expire. A new token lasts 90 days unless you pass `--expires-in-days` with anything
from 1 to 365, and `sotto token ls` shows when each one ends. Two weeks before that, `sotto run` and
`sotto export` print a warning in the CI log.

Token commands use the logged-in user's access and the selected environment. In an organisation
environment, only an admin or owner can manage machine tokens. Listings contain active-token
metadata only: revoked and expired tokens are omitted, and the credential printed once by
`sotto token create` cannot be retrieved by listing. JSON includes `token_id`, `name`,
`created_by`, `beneficiary_id`, `beneficiary_status`, `expires_at` and `expires_in_days`;
expiry fields may be null. The `token_id` is the ID to revoke, not the token's name or the
`SOTTO_TOKEN` secret.

Use these commands to inspect, replace and revoke a token. The environment override applies to
this command only:

```sh
sotto token ls
sotto token ls --json
sotto --env staging token ls --json
sotto token create --name ci
sotto token revoke <token-id>
```

To replace a CI token, identify the old ID in the listing, create a replacement, update the CI
secret and verify CI uses it, then revoke the old ID with `sotto token revoke <token-id>`.
Revocation immediately stops that token from authenticating to the API; it does not rotate the
environment key. For an organisation environment, see the existing `sotto rotate` guidance
when key rotation is needed. Neither revocation nor rotation can erase plaintext that was already
copied.

### Interactive dashboard

From an initialised project, run `sotto` without a subcommand to browse its local secrets:

```sh
sotto
```

A local identity must exist and be unlocked before the dashboard opens. Sotto prompts for the
master password when needed. The dashboard requires terminals on stdin, stdout, and stderr.
If one is missing, CI is active, or `TERM=dumb`, a bare invocation writes help to stderr and exits
with code 2.
Use `sotto --help` to request help explicitly.

Use the arrow keys or `j` and `k` to navigate. Press `/` to search, `?` for help, Tab to switch to the next environment and Shift+Tab to switch to the previous one. This switch lasts only for the dashboard session; `sotto env use` changes the
project's default. Press `r` to reveal or conceal the selected value, `R` to reload the current
environment's local secrets, `c` to copy it to the clipboard, and `q` to quit. `Esc` closes the
current search or dialog; from the main view, it clears an active search or quits.

Press `h` to [browse and restore local secret history](LOCAL-HISTORY.md) (English guide).

To create a secret from normal dashboard navigation (not while typing a search or
editing a field):

1. Press `n` to open New Secret.
2. Enter a synthetic name such as `DEMO_API_KEY`, then press Tab to move to the value.
3. Enter a dummy value such as `demo-only`, or press `Ctrl+G` to generate a replacement.
4. Press `Enter` to save.

In New mode, Tab and Shift+Tab move between the name and value fields. Select an
existing secret and press `e` to edit its value; Edit does not rename it.
New rejects an existing live name and leaves the dialogue open, so use Edit to update it.

Values start masked. `Ctrl+R` shows or hides the draft value. `Ctrl+G` replaces it
with a generated 32-character string, but does not save it. `Enter` saves the
dialogue even from the name field; `Esc` discards the unsaved draft and closes it.
This text editor cannot edit non-UTF-8 values; see [file-backed secrets](README.md#file-backed-secrets).

Saving changes the selected local environment only. It does not sync to the server.
To sync later, follow [the push guidance](README.md#quick-start) and use the same
environment explicitly if you switched environments in the dashboard.

Press `t` to browse themes with a live preview. Use the arrow keys to preview each theme, then
press `Enter` to save your choice or `Esc` to cancel. The [theme precedence rules](#output-themes)
explain how command and environment overrides affect the saved preference.

### Inspect local status

Run `sotto status` to see whether a local identity exists, whether the session is unlocked, and
which project and environment the current directory selects. It reads local state. It does not
check server connectivity or prove that every stored secret can be decrypted.

```sh
sotto status
sotto status --json
```

Use `sotto status --json` in scripts. `initialized` reports whether a local identity exists, and
`unlocked` reports whether a master key is cached. `project` contains `name` and `environment`
from the nearest `sotto.toml`, or is `null` outside a configured project. A successful command can
report `unlocked: false`, so scripts must inspect that field if they need an unlocked session.

These JSON examples are illustrative. With a `sotto.toml` but no local identity:

```json
{"initialized":false,"project":{"environment":"dev","name":"demo"},"unlocked":false}
```

Without a `sotto.toml` or local identity:

```json
{"initialized":false,"project":null,"unlocked":false}
```

An absent `sotto.toml` means no project is selected. A malformed or unreadable file is an error.
See [Project configuration](#project-configuration) for the file's fields and how it is found.

### Lock, unlock and log out

For an already-initialised local identity, lock the vault, check its state, then
unlock it when you need it again:

```sh
sotto lock
sotto status
sotto unlock
```

`sotto lock` clears the cached local master-key session used by subsequent CLI
commands. It does not delete your identity, encrypted vault or saved sync-server
login. `sotto unlock` uses your master password when no valid cached session is
available. Commands that need local decryption also request unlocking when needed.
See [Inspect local status](#inspect-local-status) for the status fields.

The local session lasts 12 hours from when the key is cached, not from your last
activity. Expiry is checked when the cached key is read. Running `sotto unlock`
while already unlocked does not extend that lifetime. Neither locking nor expiry
clears plaintext already held by running applications.

To clear the CLI's saved sync-server login as well, run both commands:

```sh
sotto lock
sotto logout
```

`sotto logout` removes the CLI's stored server session token, independently of the
local unlock cache. It does not sign out browser sessions or other devices.

### Cloud status

To inspect the configured server and your account's Cloud eligibility, first log in:

```sh
sotto login
sotto cloud status
sotto cloud status --json
```

The command needs an active login but does not unlock the local vault or open a browser. It reports the configured `server`, the server's `server_info`, the account `eligibility`, and a `billing_url` only when the returned state says billing is available. The human-readable output also shows `actions`, `next_actions`, and any optional `paid_through_epoch`, `recovery_until_epoch`, or `export_until_epoch` values. A missing `server_info` or `eligibility` means that an older server does not expose that endpoint; it is not proof that access is allowed or denied.

The JSON form is useful for scripts. Its top-level shape is:

```json
{
  "server": "https://getsotto.co.uk",
  "billing_url": "https://getsotto.co.uk/cloud",
  "server_info": {
    "deployment_mode": "cloud",
    "entitlement_model": "organisation_tiers_v1"
  },
  "eligibility": {
    "model": "person_eligibility_v1",
    "state": "paid",
    "deployment_mode": "cloud",
    "account_initialized": true,
    "billing_available": true,
    "paid_through_epoch": 1798761600,
    "recovery_until_epoch": null,
    "export_until_epoch": null,
    "actions": {
      "setup": false,
      "billing": false,
      "export": false,
      "revoke": true
    },
    "next_actions": ["revoke"],
    "payer": "personal"
  }
}
```

The example is synthetic; `actions` and the optional dates come from the returned account state, and older servers can return null for either endpoint. `sotto cloud status` only reports status and may print a billing URL. It does not start a purchase or change eligibility. For local vault and environment diagnostics, use `sotto status`; that view is separate from the server and account information above.

To add or remove an email contact for Cloud notices, see the [email contact guide](CLOUD-EMAIL.md).

To move personal billing to an organisation from the Sotto Cloud account page, see the
[billing transfer guide](CLOUD-BILLING-TRANSFER.md).

### Output themes

The CLI ships five built-in themes: `nord` (the default), `sordino`, `terminal`, `monochrome`,
and `tokyo-night`. Manage them with `sotto theme`:

```sh
sotto theme ls        # list available themes; the active one is marked
sotto theme set nord  # save a preference for later commands
sotto theme current   # print the theme this shell resolves to
```

`--theme <name>` picks a theme for one command. `SOTTO_THEME` sets it for a shell, and
`sotto theme set` saves it. Precedence is `--theme`, then `SOTTO_THEME`, then the saved
preference, then `nord`; an unknown name warns on standard error and falls back to `nord`.

For example, the first command prints `sordino` and the second prints `nord` because
`--theme` takes precedence. Both commands leave the saved preference unchanged.

```sh
SOTTO_THEME=sordino sotto theme current
SOTTO_THEME=sordino sotto --theme nord theme current
```

Styling applies to interactive terminals only. `--plain`, a non-empty `NO_COLOR` (the
[no-color.org](https://no-color.org) contract), CI environments, piped standard output, and
redirected standard input each suppress colour and decoration while keeping the selected
palette, so scripts and logs read plain text.

Custom themes are TOML files in the `themes` directory inside your platform data directory:
`~/Library/Application Support/sotto` on macOS, `%APPDATA%\sotto` on Windows, and
`$XDG_DATA_HOME/sotto` or `~/.local/share/sotto` on Linux (`SOTTO_DATA_DIR` moves that
directory). Each `*.toml` file needs the tokens below and takes its name from a `name` field,
or from the filename when the field is absent; a file that fails to parse is skipped. Colours
accept hex values, ANSI colour names, `ansi(<index>)` indices, and `default`.
Both the theme list and the dashboard picker show the built-in presets first, followed
by custom themes sorted by their displayed names, ignoring case.

```toml
bg = "#120024"
fg = "#ffffff"
accent = "#ff007f"
success = "#00ff66"
warning = "#ffaa00"
error = "#ff0033"
muted = "#775588"
border = "#331144"
```

Save the example as `dusk.toml` outside the `themes` directory to check it first.
Validation neither installs the theme nor changes your selection.

```console
$ sotto theme validate ./dusk.toml
./dusk.toml is a valid theme (name: dusk)
```

To install it, copy `dusk.toml` into the `themes` directory. Apply it with
`sotto theme set dusk`, or for one command with `sotto --theme dusk <command>`.

### Restore an earlier secret version

Start in an existing configured project and keep the same environment selected throughout.
You need a logged-in session and an unlocked local store. History comes from the server:
values that have never been pushed are not available there for recovery.

```sh
sotto history DATABASE_URL
```

Choose a readable, positive version number from the history. The example below uses `2`;
replace it with an available version, without the displayed `v` prefix.

```sh
sotto rollback DATABASE_URL 2
sotto push
```

Rollback restores the chosen value as a new local version. It does not erase or rewrite
older history, and the server is not updated until the subsequent push.

For metadata-only JSON, use:

```sh
sotto history DATABASE_URL --json
```

Each row has `version`, `readable` (whether the value could be decrypted) and `size_bytes`
(the plaintext byte count, or null for an unreadable version). No values are printed.
By contrast, `--reveal` prints secret values; it cannot be combined with `--json`.

If there is no server history, check the selected environment and whether it has been
pushed. Pushing now cannot recover older values that were never synced. For an unreadable
version, follow the CLI's suggestion to run `sotto pull` and try again; pulling does not
guarantee that a version can be decrypted with the available keys.

If you never pushed that version,
[check local history on the device where you edited the value](https://getsotto.co.uk/restore-sotto-secret-version).

For shell scripts and CI, see the [CLI scripting and exit-status reference](CLI-SCRIPTING.md).

### Environment variables

The CLI reads these variables:

- `SOTTO_SERVER`: the server URL, overriding the one saved by `sotto login`. With `SOTTO_TOKEN`,
  it is required unless `sotto login` saved a server on that machine.
- `SOTTO_TOKEN`: a machine token. `sotto run` and `sotto export` then read the token's environment
  instead of the local vault.
- `SOTTO_PASSWORD`: the master password, for scripts that cannot answer a prompt. Prefer the hidden
  prompt where you can.
- `SOTTO_SECRET_KEY`: the Secret Key from your Emergency Kit, for `sotto setup` without a prompt.
- `SOTTO_DATA_DIR`: moves the local data directory, which holds the encrypted store, saved settings
  such as the server, and custom themes.
- `SOTTO_THEME` and `NO_COLOR`: output styling; see [Output themes](#output-themes).

## Self-hosting

One command brings up a complete deployment - Postgres, the server, and Caddy with automatic
HTTPS - from [`deploy/docker-compose.prod.yml`](deploy/docker-compose.prod.yml); the runbook is
[`deploy/README.md`](deploy/README.md). The pieces also work standalone: serve the web app and API
from **one origin** (so the session cookie and CSP stay same-origin) - the included
[`Caddyfile`](Caddyfile) serves `web/dist` and reverse-proxies the API, with security headers;
[`Dockerfile`](Dockerfile) builds the server image (migrations run on boot).

`SOTTO_DEPLOYMENT_MODE` defaults to `self_hosted`. In that mode the server applies no plan limits
or other hosted-service restrictions, and it needs no Stripe account. The `cloud` mode is for the
service Sotto operates; read the runbook before you set it.

Point the CLI at your server once; later commands reuse it:

```sh
sotto login --server https://sotto.example.com
```

On a fresh CLI configuration, the web link used by `sotto share` also uses this
server URL. If your API and web app have different origins, `--server` still
selects the sync/API server, while `--web` sets the web-app base URL for
generated share links:

```sh
sotto login --server https://api.example.test --web https://app.example.test
```

The CLI saves the web URL separately. A later login with `--server` alone
preserves the previous `--web` setting, even when you switch servers. To return
to same-origin share links, set both URLs explicitly:

```sh
sotto login --server https://sotto.example.com --web https://sotto.example.com
```

The `--web` flag does not redirect API requests or configure server-side
cookies, CORS, OAuth, CSP or the web build.

## Architecture

```text
CLI (native) ─────┐
                  ├── sotto-core ── versioned encrypted data
Web client (WASM) ┘                         │
                                            ▼
                                  sync/API server
                               (ciphertext + metadata)
```

The workspace contains four crates:

- `crates/core` - shared cryptographic types and the complete crypto implementation.
- `crates/cli` - the `sotto` command-line interface and primary native client.
- `crates/server` - the Axum-based synchronisation API.
- `crates/wasm` - `wasm-bindgen` bindings that expose the core to web clients.

The browser client in `web/` is a React and Vite app that runs the core through `crates/wasm`.

## Prerequisites

- [Rustup](https://rustup.rs/) with stable Rust 1.89 or newer
- The `clippy` and `rustfmt` components
- The `wasm32-unknown-unknown` target
- For the web client: Node.js 22 (what CI uses) and `wasm-pack` (CI pins v0.15.0)
- For the server and its database tests: Postgres 16, which `docker compose up -d` provides
- For the script checks: Python 3.11 or newer

The checked-in `rust-toolchain.toml` asks Rustup to install the required components and
target automatically.

## Developing

Clone the repository, then build and test the workspace:

```sh
git clone https://github.com/getsotto/sotto.git
cd sotto

cargo build --workspace
cargo test --workspace
```

`cargo test --workspace` needs no database, so it skips the server's integration tests and the
CLI's end-to-end test without failing. To run them, start the local Postgres and opt in with
`SOTTO_RUN_DB_TESTS=1`; they refuse a `DATABASE_URL` that points anywhere but this machine:

```sh
docker compose up -d
DATABASE_URL=postgres://sotto:sotto@localhost:5432/sotto SOTTO_RUN_DB_TESTS=1 \
  cargo test -p sotto-server -p sotto-cli
```

Use the CLI locally (no server required):

```sh
cargo run -p sotto-cli -- --help
cargo run -p sotto-cli -- init                 # create an identity + project; prints your Emergency Kit
cargo run -p sotto-cli -- set DATABASE_URL     # hidden prompt
cargo run -p sotto-cli -- run -- your-command  # inject secrets as env vars into a subprocess
```

Secrets are encrypted at rest in a local SQLite store; the master key is cached in the OS keychain
with a TTL. Syncing to a server (`login`/`push`/`pull`/`setup`/`share`) is optional.

### Running the server

The server needs Postgres (a `docker compose up -d` brings one up for local use):

```sh
DATABASE_URL=postgres://sotto:sotto@localhost:5432/sotto cargo run -p sotto-server
curl http://127.0.0.1:8080/health   # → ok
```

GitHub OAuth login requires `GITHUB_CLIENT_ID` / `GITHUB_CLIENT_SECRET`. For any non-local
deployment also set `SOTTO_PUBLIC_URL` to the server's externally reachable origin - it builds the
GitHub callback URL and must match the OAuth app's registered callback (it otherwise defaults to
`http://localhost:8080`) - and, for the web client, `SOTTO_WEB_ORIGIN`. Without OAuth the server
still boots (serving `/health` and running migrations), but login and every authenticated endpoint
(sync, share creation) are unavailable.

### Web client

The browser client runs the same crypto core via WebAssembly (`web/`):

```sh
cd web
npm ci
npm run dev        # dev server (proxies the API to localhost:8080)
npm run build      # production bundle → web/dist (strict CSP + Subresource Integrity)
npm run typecheck  # TypeScript checks; needs the WASM bindings a build generates
npm test           # unit tests (Vitest)
npm run smoke      # load the WASM core under Node and exercise it
```

The Playwright funnel suite (`npm run e2e`) needs a database and a production build first;
[`web/e2e/README.md`](web/e2e/README.md) explains the setup.

## Development checks

Run the same core checks used by CI:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Supply-chain policy is defined in `deny.toml` and checked in CI with
[`cargo-deny`](https://github.com/EmbarkStudios/cargo-deny):

```sh
cargo deny check
```

The `supply-chain` CI job audits the whole lockfile with `scripts/check-cargo-audit`. The
[lockfile audit guide](.ci/cargo-audit.md) covers the pinned cargo-audit version, the policy tests,
and the rules for the dormant lockfile exceptions.

The cross-implementation gate proves the native and WASM builds agree - native-produced ciphertext
decrypts byte-for-byte in WASM from shared golden vectors:

```sh
wasm-pack test --node crates/wasm
```

The web build, its dependency audit, and the README translation check (`scripts/check-readme-i18n`)
also run in CI (`.github/workflows/ci.yml`). [CONTRIBUTING.md](CONTRIBUTING.md) links the guides for
fuzzing, Kani proofs, coverage, and the assurance checks.

## Telemetry

The **server** sends one anonymous ping per day (the first 10-20 minutes after boot) to
`https://getsotto.co.uk/telemetry/v1/ping`, so we can count active instances and see which
versions are in the wild. The response names the latest release, and the server logs a line when
it is running an outdated version. This is the **entire** payload - the sending code is
[`crates/server/src/telemetry.rs`](crates/server/src/telemetry.rs), and a unit test pins the
payload to exactly these four fields:

```json
{ "instance_id": "0d0972a6-…", "version": "0.2.0", "os": "linux", "arch": "x86_64" }
```

`instance_id` is a random UUID generated once and stored in your database - derived from nothing,
so it identifies no hardware, host, or account; deleting it makes the instance a fresh anonymous
counter. The ingest side stores no IP addresses and no derived location. There are no org, member,
or secret counts, and no usage events. The **CLI, web client, and WASM never send anything**.

Opt out with `SOTTO_TELEMETRY=off` (or the cross-tool
[`DO_NOT_TRACK=1`](https://consoledonottrack.com)) - when disabled the task is never started and
no request is ever made. `SOTTO_TELEMETRY_URL` redirects the ping (e.g. to aggregate a private
fleet), and records idle for 12 months are purged from the hosted census.

## Security

Sotto's model is zero-knowledge: plaintext secrets and usable decryption keys stay on client
devices, and the server sees only ciphertext plus minimal metadata. This is implemented but **not
yet independently audited** - see [SECURITY.md](SECURITY.md) for the model, the honest metadata
exposure, how the (re-fetched, weaker) web surface is hardened, and how to verify signed releases.
The full adversary model, guarantees, and explicit non-goals are published in
[THREAT-MODEL.md](THREAT-MODEL.md). Report vulnerabilities privately per SECURITY.md.

The scope and evidence prepared for an independent audit are in [SECURITY-AUDIT-SCOPE.md](SECURITY-AUDIT-SCOPE.md).

## Contributing

Sotto is Apache-2.0 and welcomes contributions. Start at [CONTRIBUTING.md](CONTRIBUTING.md);
[good first issues](https://github.com/getsotto/sotto/issues?q=is%3Aissue+is%3Aopen+label%3A%22good+first+issue%22)
are labelled, and questions that are not bugs belong in
[Discussions](https://github.com/getsotto/sotto/discussions).

Please report vulnerabilities privately per [SECURITY.md](SECURITY.md).

## Licence

Licensed under the [Apache License, Version 2.0](LICENSE) - all crates and the web client.
You may not use this project except in compliance with the License. Unless required by
applicable law or agreed to in writing, software distributed under the License is distributed
on an "AS IS" BASIS, WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND.
