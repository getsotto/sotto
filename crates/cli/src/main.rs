//! The `sotto` CLI - local, end-to-end-encrypted secret management.
//!
//! This binary is the IO layer: it parses arguments, resolves paths and config, prompts for the
//! master password (hidden, or `SOTTO_PASSWORD`), enforces TTY-safe output, and renders results.
//! All logic lives in the `sotto_cli` library.

use std::collections::BTreeSet;
use std::io::{self, IsTerminal, Read, Write};
#[cfg(unix)]
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use clap::{Args, CommandFactory, Parser, Subcommand};
use inquire::Confirm;
use zeroize::{Zeroize, Zeroizing};

use sotto_cli::agent_approvals::{session_fingerprint, ApprovalStore};
use sotto_cli::agent_runner::{self, TaskRunFailure, TaskRunReason, TaskRunStatus};
use sotto_cli::agent_tasks::{ApprovalMode, TaskDeclaration};
use sotto_cli::clipboard;
use sotto_cli::commands::App;
use sotto_cli::config::{self, Config};
use sotto_cli::dotenv;
use sotto_cli::error::{Error, Result};
use sotto_cli::export::{self, ExportFormat};
use sotto_cli::keychain::{Keychain, OsKeychain};
use sotto_cli::prompts;
use sotto_cli::remote;
use sotto_cli::session;
use sotto_cli::store::Store;
use sotto_cli::tui;
use sotto_cli::vault::Vault;

mod access_workflow;
mod agent_session_cli;
mod agent_setup;
mod broker_cli;
mod mcp_worker_file;
mod workload_cli;

/// How long an unlocked session lasts before the master password is needed again.
const SESSION_TTL: Duration = Duration::from_secs(12 * 60 * 60);
/// Keychain service name under which the secret key and session are stored.
const KEYCHAIN_SERVICE: &str = "sotto";

#[derive(Parser)]
#[command(
    name = "sotto",
    version,
    about = "End-to-end-encrypted secret management"
)]
struct Cli {
    /// Use this environment for this command (overrides the project's configured default).
    #[arg(long, global = true)]
    env: Option<String>,
    /// Use this theme for output styling (nord, sordino, terminal, monochrome, tokyo-night, or custom).
    #[arg(long, global = true)]
    theme: Option<String>,
    /// Disable all colour and styling in output.
    #[arg(long, global = true)]
    plain: bool,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Set up the current directory as a Sotto project (creates an identity on first run).
    Init {
        /// Project name (defaults to the directory name).
        #[arg(long)]
        name: Option<String>,
        /// Create the project inside an organisation (shareable with that team).
        #[arg(long)]
        org: Option<String>,
    },
    /// Read Sotto Access workflow records.
    Access(access_workflow::AccessArgs),
    /// Manage organisations (teams).
    Org {
        #[command(subcommand)]
        command: OrgCommand,
    },
    /// Share the active environment with an organisation member (by their user id).
    Grant {
        /// The member's user id (from `sotto org invite` or `sotto org members`).
        user_id: String,
    },
    /// Rotate the active environment's vault key (re-key + re-grant its current members).
    Rotate,
    /// Manage machine tokens (CI / service access) for the active environment.
    Token {
        #[command(subcommand)]
        command: TokenCommand,
    },
    /// Clone a shared environment onto this device (run in the destination directory).
    Clone {
        /// The project id (told to you by whoever granted access).
        project_id: String,
        /// The environment id to clone.
        env_id: String,
        /// Local name for the cloned environment (defaults to its real name via the org key).
        #[arg(long = "as")]
        as_name: Option<String>,
        /// Local label for the project (defaults to "shared").
        #[arg(long)]
        name: Option<String>,
        /// The owning organisation id (from the grantor), so later pushes match the server.
        #[arg(long)]
        org: Option<String>,
    },
    /// Log in to the sync server (opens a browser for OAuth).
    Login {
        /// The sync server URL for self-hosted instances (persisted; defaults to the hosted
        /// instance at https://getsotto.co.uk).
        #[arg(long)]
        server: Option<String>,
        /// The web app origin, for building share links (defaults to the server URL).
        #[arg(long)]
        web: Option<String>,
    },
    /// Log out of the sync server (clear the stored session token).
    Logout,
    /// Show the Cloud server, eligibility and safe next actions without unlocking the vault.
    Cloud {
        #[command(subcommand)]
        command: CloudCommand,
    },
    /// Create a one-time / expiring share link for a secret and print it.
    #[command(
        after_help = "Interactive selection:\n  Omitting NAME opens a secret picker. After a secret is selected, each omitted limit opens its own menu: view presets are 1, 2, 3, 5 and 10 plus custom (1-100); lifetime presets are no expiry, 1 hour, 1 day, 7 days and 30 days plus custom (1-2592000 seconds). Supplying NAME skips only the secret picker. --views and --expire each skip their corresponding limit menu. Press Esc or Ctrl-C to cancel a selection.\n\nNon-interactive use:\n  Scripts must supply NAME. Omitted limits retain the defaults of one view and no expiry. --no-copy controls clipboard behaviour only; it does not skip selection menus. Unlock and --passphrase prompts may still apply.\n\nExamples:\n  sotto share DATABASE_URL\n  sotto share DATABASE_URL --views 3 --expire 3600"
    )]
    Share {
        /// The secret name to share.
        name: Option<String>,
        /// How many times the link may be viewed before it burns (1-100; default: 1).
        #[arg(
            long,
            value_parser = clap::value_parser!(i32).range(1..=sotto_cli::remote::share::MAX_VIEWS as i64)
        )]
        views: Option<i32>,
        /// Link lifetime in seconds (1-2592000; default: no expiry).
        #[arg(
            long,
            value_parser = clap::value_parser!(i64).range(1..=sotto_cli::remote::share::MAX_TTL_SECONDS)
        )]
        expire: Option<i64>,
        /// Protect the link with a passphrase (prompted; a second factor beyond the link).
        #[arg(long)]
        passphrase: bool,
        /// Copy the generated share URL to the clipboard.
        #[arg(short = 'c', long)]
        copy: bool,
        /// Disable the default clipboard copy in an interactive terminal.
        #[arg(long)]
        no_copy: bool,
    },
    /// Reconcile with the server, then upload remaining local changes.
    #[command(after_help = r#"Examples:
  sotto push
  sotto push --env staging

Syncs one environment in the current project, not every project or environment.
Without --env, uses the saved default. --env changes only this invocation.

Requires an existing local project and environment, a server login, and an
unlocked local vault. Sotto prompts to unlock it when needed. Start with
sotto init for a new project, or sotto setup / sotto clone on another device;
login alone does not recreate the project.

Push first applies a fresh server snapshot locally, then uploads the remaining
changes. It can update local state before uploading."#)]
    Push,
    /// Download the active environment's secrets from the server into the local store.
    #[command(after_help = r#"Examples:
  sotto pull
  sotto pull --env staging

Syncs one environment in the current project, not every project or environment.
Without --env, uses the saved default. --env changes only this invocation.

Requires an existing local project and environment and a server login. Start
with sotto init for a new project, or sotto setup / sotto clone on another
device; login alone does not recreate the project. Pull does not require
unlocking the local vault.

Pull applies the server's encrypted snapshot locally. It does not upload local
changes."#)]
    Pull,
    /// Set up this device from the server using your Emergency Kit (run after `login`).
    Setup,
    /// DANGER: reset your account with fresh keys (for a lost Emergency Kit; run after `login`).
    /// Everything encrypted under the old keys becomes permanently unreadable; org admins must
    /// re-grant your shared environments.
    Reset {
        /// Skip the interactive confirmation.
        #[arg(short = 'y', long)]
        yes: bool,
    },
    /// Unlock the store for this session.
    Unlock,
    /// Lock the store (clear the cached session).
    Lock,
    /// Manage project-declared tasks for local agent workflows.
    #[command(
        after_help = "Examples:\n  sotto task show build-docs\n  sotto task validate\n  sotto task approve test --env dev\n  sotto task approvals\n  sotto task run test --env dev\n  sotto task revoke test --env dev\n\nTask approval requires a local interactive terminal. Running a task requires a current approval and an unlocked Sotto session. Approved project code receives plaintext secrets from the selected environment; Sotto is not a sandbox."
    )]
    Task {
        #[command(subcommand)]
        command: TaskCommand,
    },
    /// Verify a short-lived GitHub Actions workload identity.
    Workload {
        #[command(subcommand)]
        command: workload_cli::WorkloadCommand,
    },
    /// Grant and serve bounded model requests over a private stdio channel.
    Broker {
        #[command(subcommand)]
        command: broker_cli::BrokerCommand,
    },
    /// Manage local execution limits for approved tasks in this checkout.
    Session {
        #[command(subcommand)]
        command: agent_session_cli::SessionCommand,
    },
    /// Set up and check local agent workflows.
    Agent {
        #[command(subcommand)]
        command: agent_setup::AgentCommand,
    },
    /// Start a local MCP server over stdio for project-declared agent tasks.
    #[command(
        after_help = "The server uses stdin/stdout for MCP messages. Configure your MCP host to launch `sotto mcp` from the project directory. Run `sotto unlock` separately before calling run_task."
    )]
    Mcp {
        /// Pin every tool request to this local execution session.
        #[arg(long)]
        session: Option<String>,
        /// Pin the server to the worker session named in this absolute file path.
        #[arg(long, conflicts_with = "session")]
        worker_file: Option<PathBuf>,
    },
    /// Show identity, session, and project status.
    Status {
        /// Output as a JSON object.
        #[arg(long)]
        json: bool,
    },
    /// Set a secret. Reads the value from a hidden prompt unless --value/--stdin is given.
    #[command(
        after_help = "Input modes:\n  Without --value or --stdin, enter the value at the hidden prompt.\n  --stdin reads until EOF and preserves every byte, including line endings and trailing newlines. It does not trim or interpolate input. A redirected file becomes one complete secret value, not a dotenv import.\n  --value and --stdin cannot be combined. Real credentials passed with --value may appear in shell history and process arguments.\n\nBefore piping input:\n  Initialise the local store and project, and unlock the local identity first. --stdin replaces only the value prompt; it does not bypass these requirements or grant write access through a machine token.\n\nExamples (POSIX shell):\n  sotto set DATABASE_URL\n  sotto set PRIVATE_KEY --stdin < ./example-key.txt\n  printf '%s' 'example-value' | sotto set EXAMPLE --stdin\n\nThe pipeline uses a synthetic value. printf avoids the extra newline commonly added by echo. Do not put real credentials in an inline shell example: they can still enter shell history."
    )]
    Set {
        name: String,
        /// Provide the value inline (warning: visible in shell history and process arguments).
        #[arg(long, conflicts_with = "stdin")]
        value: Option<String>,
        /// Read the complete value from standard input until EOF, without trimming.
        #[arg(long)]
        stdin: bool,
    },
    /// Print a secret's value. Refuses to print to a terminal without --reveal.
    #[command(
        after_help = "Interactive selection:\n  Omitting NAME opens a picker when stdin, stdout, and stderr are terminals, TERM is not dumb, and CI is not active. Scripts must supply NAME. A picker selection is copied to the clipboard automatically unless --no-copy is used. --no-copy does not allow plaintext terminal output; use --reveal to print it. Supplying NAME alone does not copy.\n\nExamples:\n  sotto get\n  sotto get DATABASE_URL --copy\n  sotto get DATABASE_URL --reveal\n  sotto get BUILD_CERT --at-version 1 | openssl dgst -sha256"
    )]
    Get {
        name: Option<String>,
        /// Allow printing the secret to a terminal.
        #[arg(long)]
        reveal: bool,
        /// Copy the secret to the clipboard instead of printing it.
        #[arg(short = 'c', long, conflicts_with = "reveal")]
        copy: bool,
        /// Do not copy the secret to the clipboard in an interactive terminal.
        #[arg(long, conflicts_with = "copy")]
        no_copy: bool,
        /// Read this version from the local history instead of the current value (1 or greater).
        #[arg(long, value_name = "N", value_parser = clap::value_parser!(i64).range(1..))]
        at_version: Option<i64>,
    },
    /// List secret names in the active environment.
    Ls {
        /// Output as a JSON array.
        #[arg(long)]
        json: bool,
    },
    /// Remove a secret.
    #[command(
        after_help = "Selection and confirmation:\n  Omitting NAME opens a picker when stdin, stdout, and stderr are terminals, TERM is not dumb, and CI is not active. Scripts must supply NAME. When prompting is available, under those same conditions, removal asks for confirmation, with No as the default. --yes (-y) skips only that confirmation: it does not skip the picker for an omitted NAME or an unlock prompt. When prompting is not available, a named removal goes ahead without asking, with or without --yes.\n\nScope:\n  The secret is removed from the selected environment in the local store; sotto push sends the removal, unless another device saved a newer version of the secret first: push then keeps that version and the secret stays. This does not revoke the credential at its provider or securely erase earlier versions.\n\nExamples:\n  sotto rm DEMO_OBSOLETE_KEY\n  sotto rm DEMO_OBSOLETE_KEY --env staging --yes\n  sotto push --env staging"
    )]
    Rm {
        name: Option<String>,
        /// Skip the interactive confirmation.
        #[arg(short = 'y', long)]
        yes: bool,
    },
    /// Show a secret's version history (from the server; run after `login`).
    #[command(
        after_help = "Examples:\n  sotto history DATABASE_URL\n  sotto history DATABASE_URL --json\n  sotto history DATABASE_URL --reveal\n\nHistory and rollback use the server and require login and an unlocked local store. History normally shows version numbers and sizes; --json prints metadata as a JSON array with version, readable, and size_bytes fields. --reveal prints plaintext values."
    )]
    History {
        name: String,
        /// Show each version's value, not just its number and size.
        #[arg(long, conflicts_with = "json")]
        reveal: bool,
        /// Output metadata as a JSON array without secret values.
        #[arg(long, conflicts_with = "reveal")]
        json: bool,
    },
    /// Restore an old version of a secret as a new version (local until you `push`).
    #[command(
        after_help = "Examples:\n  sotto history DATABASE_URL\n  sotto rollback DATABASE_URL 2\n  sotto push\n\nChoose an available version from history and pass its number without the displayed v prefix. Rollback restores that value as a new local version without erasing history; sotto push synchronises it. History and rollback require login and an unlocked local store."
    )]
    Rollback {
        name: String,
        /// The version to restore (1 or greater; see `sotto history`).
        #[arg(value_parser = clap::value_parser!(i64).range(1..))]
        version: i64,
    },
    /// Run a command with the environment's secrets injected as environment variables.
    #[command(
        after_help = "Examples:\n  sotto run -- npm start\n  sotto run --env staging -- npm test\n  sotto run -- python -c \"print('hello')\"\n\nSotto options go before --; the command and its arguments go after it."
    )]
    Run {
        /// The command and its arguments (after `--`).
        #[arg(
            num_args = 1..,
            required = true,
            trailing_var_arg = true,
            allow_hyphen_values = true
        )]
        args: Vec<String>,
    },
    /// Export local plaintext secrets or download an encrypted Cloud bundle.
    #[command(
        after_help = "Examples:\n  sotto export --format dotenv > .env\n  sotto export --cloud ./example-export.json\n\nOrdinary export prints plaintext values from the active environment. --cloud downloads an encrypted account export from the configured server. It does not copy the current environment as plaintext. Cloud export requires login and server export eligibility. It does not require the local vault to be unlocked."
    )]
    Export {
        /// Output format.
        #[arg(long, value_enum, default_value_t = ExportFormat::Dotenv)]
        format: ExportFormat,
        /// Allow writing to a terminal.
        #[arg(long)]
        reveal: bool,
        /// Download the encrypted Cloud exit bundle instead of rendering plaintext.
        #[arg(long, value_name = "PATH")]
        cloud: Option<PathBuf>,
    },
    /// Import .env secrets or restore an encrypted Cloud bundle.
    #[command(after_help = r#"Examples:
  sotto import .env
  sotto import --dry-run --env staging .env.staging
  sotto import --cloud ./example-export.json

--dry-run lists, in file order, whether each assignment would add a name or update one that already exists in the environment, and writes nothing. A name assigned twice is reported as an add and then an update. It cannot be combined with --cloud.

Cloud import reads the local encrypted bundle without server login. It requires the original Secret Key and master password. The bundle does not replace either. Cloud import refuses a local store that already has an identity. Use --cloud for an encrypted bundle. Ordinary dotenv import does not accept it.

Values are imported literally: $OTHER and ${OTHER} are not expanded, and an inline # is part of the value; whole lines beginning with # are comments. Unquoted surrounding whitespace is trimmed, while matching quotes preserve spaces inside the value. Single-quoted values are literal. Double-quoted values decode \n, \r, \t, \\, and \". Physical multiline values are unsupported; use a double-quoted \n escape to store a newline."#)]
    Import {
        /// Path to a .env file or encrypted Cloud bundle.
        file: PathBuf,
        /// Restore an encrypted Cloud exit bundle instead of importing dotenv values.
        #[arg(long)]
        cloud: bool,
        /// Show which names a dotenv import would add or update, without writing anything.
        #[arg(long, conflicts_with = "cloud")]
        dry_run: bool,
    },
    /// Check that all names in a dotenv template exist in an environment.
    #[command(
        after_help = "Examples:\n  sotto check .env.example\n  sotto env template --env dev | sotto check --stdin --env staging\n  sotto check --machine .env.example --json\n\nExits 0 when all required names exist, or nonzero when names are missing or an error occurs. Empty assignments declare required names. Extra vault entries are allowed.\n\nWith --machine, set both SOTTO_TOKEN and SOTTO_SERVER. The token fixes the environment, so --env is rejected, and no saved login, default server or local vault is used. Without --machine the local environment is checked, even when SOTTO_TOKEN is set. A missing report on stdout means the comparison did not happen."
    )]
    Check(CheckArgs),
    /// Manage the metadata of links created by `sotto share` (ciphertext and fragment keys are never listed).
    Shares {
        #[command(subcommand)]
        command: SharesCommand,
    },
    /// Manage environments.
    Env {
        #[command(subcommand)]
        command: EnvCommand,
    },
    /// Generate a shell completion script (to stdout).
    Completions {
        /// Shell to generate completions for.
        shell: clap_complete::Shell,
    },
    /// Manage output themes.
    Theme {
        #[command(subcommand)]
        command: Option<ThemeCommand>,
    },
    /// Print the data directory holding global config, themes and the local store.
    #[command(
        name = "data-dir",
        long_about = "Print the data directory holding global config, themes and the local store.\n\nThe path is SOTTO_DATA_DIR when set, otherwise the operating system default. It is printed on its own line and works before a project is initialised; the directory is not created."
    )]
    DataDir,
}

#[derive(Subcommand)]
enum ThemeCommand {
    /// List available themes (built-in presets and custom themes).
    Ls,
    /// Set the active theme.
    Set { name: String },
    /// Check a theme file without installing or selecting it.
    #[command(after_help = "Examples:\n  sotto theme validate ./themes/dusk.toml")]
    Validate {
        /// Path to the theme TOML file to check.
        path: PathBuf,
    },
    /// Show the current active theme.
    Current,
}

#[derive(Subcommand)]
enum EnvCommand {
    /// Print the effective environment name without checking for secrets.
    Current,
    /// List the project's environments (the active one is marked).
    Ls {
        /// Output as a JSON array.
        #[arg(long)]
        json: bool,
    },
    /// Set the active environment for this project.
    #[command(after_help = r#"Examples:
  sotto env ls
  sotto env use staging
  sotto env use

Choose from the project's existing local environments, shown by sotto env ls.
This command does not create an environment. It saves the chosen default in the
nearest discovered sotto.toml, in the current directory or a parent, even when
run from a project subdirectory.

For one command only, use sotto ls --env staging. This does not save a new default.

Omitting NAME opens a picker only when stdin, stdout and stderr are terminals,
CI is inactive, and TERM is not dumb. In piped/non-interactive use, CI or
TERM=dumb, provide an explicit name. Esc or Ctrl-C exits the picker without changing the saved environment.

Selection does not copy secrets or push/pull data."#)]
    Use { name: Option<String> },
    /// Compare two environments key by key (presence + "differs" markers).
    #[command(
        after_help = "Examples:\n  sotto env diff dev staging\n  sotto env diff dev staging --differences-only\n  sotto env diff dev staging --reveal\n  sotto env diff dev staging --summary-only\n\nMarkers:\n  =  key exists in both environments with the same value\n  !  key exists in both environments with different values\n  <  key exists only in the left (first) environment\n  >  key exists only in the right (second) environment\n\nValues are hidden by default. --differences-only hides keys whose values match. --reveal displays plaintext values for keys that differ in both environments."
    )]
    Diff {
        left: String,
        right: String,
        /// Hide keys whose values match in both environments.
        #[arg(long)]
        differences_only: bool,
        /// Show the differing values, not just markers.
        #[arg(long)]
        reveal: bool,
        /// Show only the counts of equal, different and environment-specific keys.
        #[arg(long, conflicts_with_all = ["reveal", "differences_only"])]
        summary_only: bool,
    },
    /// Copy secrets from one environment to another (promotion). Dry-run by default;
    /// adds and updates only - never deletes destination keys.
    #[command(
        after_help = "Examples:\n  sotto env copy dev staging\n  sotto env copy dev staging --confirm\n  sotto env copy dev staging --only FEATURE_ENDPOINT\n  sotto env copy dev staging --only FEATURE_ENDPOINT --confirm"
    )]
    Copy {
        src: String,
        dst: String,
        /// Actually apply the copy (otherwise only the plan is printed).
        #[arg(long)]
        confirm: bool,
        /// Copy only this named secret from the source environment.
        #[arg(long, value_name = "NAME")]
        only: Option<String>,
    },
    /// Print blank dotenv assignments for the selected environment's secret names.
    #[command(
        after_help = "Examples:\n  sotto env template\n  sotto env template --env staging > .env.example\n  sotto env template --prefix WEB_ > .env.example\n\nPrints one blank NAME= line per matching live secret, in alphabetical order. Values are never read or decrypted, so binary and multiline secrets are safe."
    )]
    Template {
        /// Include only names starting with this literal, case-sensitive prefix.
        #[arg(long, value_name = "PREFIX", value_parser = clap::builder::NonEmptyStringValueParser::new())]
        prefix: Option<String>,
    },
    /// Show which environments in the current project contain a secret name.
    #[command(after_help = "Example:\n  sotto env locate PAYMENTS_URL")]
    Locate {
        #[arg(value_name = "NAME")]
        name: String,
    },
}

#[derive(Subcommand)]
enum TaskCommand {
    /// List declared tasks from the current project's manifest.
    Ls {
        /// Output task names, descriptions and environments as a JSON array.
        #[arg(long)]
        json: bool,
    },
    /// Show one declared task's executable, arguments, working directory and timeout.
    Show { name: String },
    /// Compare two task manifests by name without opening a project or vault.
    #[command(
        after_help = "Before approving a task, compare the previous manifest with the proposed one:\n  sotto task diff before.toml sotto.tasks.toml\n\nReview the values in the files themselves. The comparison lists changed fields only."
    )]
    Diff { before: PathBuf, after: PathBuf },
    /// Validate `sotto.tasks.toml` without opening the local secret store.
    Validate {
        /// Show the path of the manifest that was validated.
        #[arg(long)]
        show_path: bool,
    },
    /// Check declared tasks against a required policy file.
    Policy {
        /// Policy file relative to the invocation directory (default: sotto.policy.toml at the project root).
        #[arg(long, value_name = "PATH")]
        policy: Option<PathBuf>,
        /// Output the full policy report as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Approve one declared task for one environment after reviewing its full command.
    Approve { name: String },
    /// List local task approvals for this project.
    #[command(after_help = r#"Examples:
  sotto task approvals --json
  sotto task approvals --json --env staging
  sotto task approvals deploy --env staging --json

--json prints one JSON array of stored approval records with task and environment fields.
Without --env, all stored environments for this project are listed, not just its default.
An empty result prints []. Diagnostics stay on stderr.

These records are not a guarantee that a task can currently run: a changed declaration
or resolved executable can make an old approval unusable."#)]
    Approvals {
        /// Restrict results to one exact task name.
        name: Option<String>,
        /// Output stored approval records as a JSON array.
        #[arg(long)]
        json: bool,
    },
    /// Show recent local CLI and MCP outcomes for this checkout, newest first.
    #[command(
        after_help = "Examples:\n  sotto task history --min-duration-ms 60000 --limit 5\n  sotto task history --session 123e4567-e89b-42d3-a456-426614174000 --json"
    )]
    History {
        /// Restrict results to one task name.
        name: Option<String>,
        /// Number of records to return (1 to 1000).
        #[arg(long, default_value_t = 20, value_parser = clap::value_parser!(u32).range(1..=1000))]
        limit: u32,
        /// Restrict results to CLI or MCP runs.
        #[arg(long, value_parser = ["cli", "mcp"])]
        source: Option<String>,
        /// Restrict results to one canonical session UUID.
        #[arg(long, value_parser = parse_history_session)]
        session: Option<String>,
        /// Include runs that took at least this many milliseconds.
        #[arg(long, value_parser = clap::value_parser!(i64).range(0..))]
        min_duration_ms: Option<i64>,
        /// Summarise failures by task and environment in the selected runs.
        #[arg(long)]
        failure_summary: bool,
        /// Output metadata records or the failure summary as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Revoke approval for one task and environment.
    Revoke { name: String },
    /// Run one locally approved task with the selected Sotto environment.
    Run {
        name: String,
        /// Restrict this request to a named execution session ID.
        #[arg(long)]
        session: Option<String>,
        /// Output the task outcome and stable reason code as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Check the task declaration, executable and local approval without opening the vault.
    #[command(
        after_help = "Requires an explicit --env. Checking a session approval reads the unlock identifier. A check never consumes a one-time approval. Running requires an unlocked session."
    )]
    Check {
        name: String,
        /// Restrict this request to a named execution session ID.
        #[arg(long)]
        session: Option<String>,
        /// Output the approval check and stable reason code as JSON.
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum TokenCommand {
    /// Create a machine token for the active environment; prints the SOTTO_TOKEN once.
    Create {
        /// Human label for the token ("github-actions").
        #[arg(long, default_value = "ci")]
        name: String,
        /// Days until the token stops working (1-365; the server defaults to 90).
        #[arg(
            long,
            value_parser = clap::value_parser!(u32).range(1..=sotto_cli::remote::machine::MAX_LIFETIME_DAYS as i64)
        )]
        expires_in_days: Option<u32>,
    },
    /// List the active environment's machine tokens.
    Ls {
        /// Emit machine-readable JSON.
        #[arg(long)]
        json: bool,
    },
    /// Revoke a machine token (its access dies immediately; also run `sotto rotate` to re-key).
    Revoke { token_id: String },
}

#[derive(Subcommand)]
enum CloudCommand {
    /// Show server capability and account eligibility. `--json` is stable for CI diagnostics.
    Status {
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum SharesCommand {
    /// List link metadata without ciphertext or fragment material.
    Ls {
        #[arg(long)]
        json: bool,
    },
    /// Revoke one of your links by its public token.
    Revoke { token: String },
}

#[derive(Subcommand)]
enum OrgCommand {
    /// Create an organisation; prints its id.
    Create { name: String },
    /// List your organisations.
    Ls,
    /// Invite an existing Sotto user into an org by email; prints their user id.
    Invite { org_id: String, email: String },
    /// List an org's members and their ids.
    #[command(after_help = r#"Examples:
  sotto org members <org-id>
  sotto org members <org-id> --json

--json prints one {"user_id":...,"role":...,"has_keys":...} object per member, where has_keys reports whether an account public key is on file. The key itself is never printed. Stdout carries the JSON array only; diagnostics stay on stderr."#)]
    Members {
        org_id: String,
        /// Output as a JSON array.
        #[arg(long)]
        json: bool,
    },
    /// Remove a member and rotate every environment they could access.
    Remove { org_id: String, user_id: String },
    /// Show the org's plan: tier, trial, and the limits in effect.
    Plan { org_id: String },
    /// Show the org audit log, newest first (admins/owners).
    Audit {
        org_id: String,
        /// Maximum events to show (positive; server caps at 500).
        #[arg(long, value_parser = clap::value_parser!(i64).range(1..))]
        limit: Option<i64>,
    },
}

#[derive(Args)]
struct CheckArgs {
    /// Path to a dotenv template, such as .env.example.
    #[arg(required_unless_present = "stdin", conflicts_with = "stdin")]
    file: Option<PathBuf>,
    /// Read the dotenv template from standard input instead of a file.
    #[arg(long)]
    stdin: bool,
    /// Print a JSON object with a sorted `missing` array.
    #[arg(long)]
    json: bool,
    /// Compare with the environment of SOTTO_TOKEN on SOTTO_SERVER instead of the local store.
    #[arg(long)]
    machine: bool,
}

impl CheckArgs {
    fn run(
        &self,
        cwd: &Path,
        env_override: Option<&str>,
        store_path: &Path,
        keychain: &dyn Keychain,
        input: impl Read,
        output: impl Write,
    ) -> Result<()> {
        let required = self.required_names(cwd, input)?;
        let config = effective_config(cwd, env_override)?;
        let store = Store::open_read_only(store_path)?;
        ensure_unlocked(&store, keychain)?;
        let stored = App::new(&store, keychain).list(&config)?;
        // App::list returns sorted names.
        self.report(required, &stored, output)
    }

    /// Compare the template with a machine token's environment. It reads no project file, store,
    /// keychain or saved configuration, so its only settings are the two variables.
    fn run_machine(
        &self,
        cwd: &Path,
        env_override: Option<&str>,
        token: Option<String>,
        server: Option<String>,
        input: impl Read,
        output: impl Write,
    ) -> Result<()> {
        if env_override.is_some() {
            return Err(Error::Input(
                "--env cannot be used with --machine; the machine token fixes the environment"
                    .into(),
            ));
        }
        let token = Zeroizing::new(token.unwrap_or_default());
        if token.trim().is_empty() {
            return Err(Error::Input(
                "set SOTTO_TOKEN to use check --machine".into(),
            ));
        }
        let server = server
            .ok_or_else(|| Error::Input("set SOTTO_SERVER to your sync server URL".into()))?;
        // Everything local is validated before the token goes anywhere.
        let required = self.required_names(cwd, input)?;
        let token = remote::machine::parse_token(&token)?;
        let fetched = remote::machine::fetch_names(&server, &token)?;
        // stderr only, and never an error: a warning must not change what the job does.
        if let Some(warning) = fetched.expiry_warning {
            eprintln!("{warning}");
        }
        self.report(required, &fetched.names, output)
    }

    /// Read the template and return the names it requires. Values are scrubbed immediately.
    fn required_names(&self, cwd: &Path, mut input: impl Read) -> Result<BTreeSet<String>> {
        let (source, text) = match &self.file {
            Some(path) => {
                let file = cwd.join(path);
                let text = std::fs::read_to_string(&file)
                    .map_err(|e| Error::Io(format!("reading {}: {e}", file.display())))?;
                (file.display().to_string(), Zeroizing::new(text))
            }
            None => {
                let mut text = Zeroizing::new(String::new());
                input
                    .read_to_string(&mut text)
                    .map_err(|e| Error::Io(format!("reading standard input: {e}")))?;
                ("standard input".to_string(), text)
            }
        };
        // A parser diagnostic can include the contents of an invalid name.
        let mut assignments = Zeroizing::new(
            dotenv::parse(&text)
                .map_err(|_| Error::Input(format!("{source} is a malformed dotenv template")))?,
        );
        drop(text);
        Ok(assignments
            .iter_mut()
            .map(|(name, value)| {
                value.zeroize();
                std::mem::take(name)
            })
            .collect())
    }

    /// Report which of the required names are absent from `stored`, which must be sorted.
    fn report(
        &self,
        required: BTreeSet<String>,
        stored: &[String],
        mut output: impl Write,
    ) -> Result<()> {
        let missing: Vec<_> = required
            .into_iter()
            .filter(|name| stored.binary_search(name).is_err())
            .collect();

        if self.json {
            writeln!(
                output,
                "{}",
                to_json(&serde_json::json!({ "missing": missing }))?
            )?;
        } else if missing.is_empty() {
            writeln!(output, "All required names are present")?;
        } else {
            for name in &missing {
                writeln!(output, "{name}")?;
            }
        }
        if missing.is_empty() {
            Ok(())
        } else {
            Err(Error::Input("missing required names".into()))
        }
    }
}

fn main() {
    if let Err(e) = run() {
        eprintln!("error: {e}");
        std::process::exit(e.exit_code());
    }
}

fn run() -> Result<()> {
    // The clipboard owner is an implementation detail, intercepted before Clap so it cannot
    // appear in help or generated completions and cannot initialise the vault.
    if std::env::args().nth(1).as_deref() == Some("__clipboard-helper") {
        return clipboard::run_helper();
    }
    let cli = Cli::parse();

    match &cli.command {
        Some(Command::Share {
            copy: true,
            no_copy: true,
            ..
        }) => {
            return Err(Error::Input("--copy conflicts with --no-copy".into()));
        }
        Some(Command::Get {
            copy: true,
            reveal: true,
            ..
        }) => {
            return Err(Error::Input("--copy conflicts with --reveal".into()));
        }
        Some(Command::Get {
            copy: true,
            no_copy: true,
            ..
        }) => {
            return Err(Error::Input("--copy conflicts with --no-copy".into()));
        }
        _ => {}
    }

    // Completions need neither the store nor the keychain - handle before touching either.
    if let Some(Command::Completions { shell }) = &cli.command {
        clap_complete::generate(*shell, &mut Cli::command(), "sotto", &mut io::stdout());
        return Ok(());
    }

    // The data directory lookup is pure path resolution: handle it before the store, keychain or
    // theme config are touched, so it works in a fresh environment and never creates the directory.
    if let Some(Command::DataDir) = &cli.command {
        return print_data_dir(&sotto_cli::paths::data_dir()?);
    }

    if let Some(Command::Env {
        command: EnvCommand::Current,
    }) = &cli.command
    {
        let config = effective_config(&std::env::current_dir()?, cli.env.as_deref())?;
        println!("{}", config.environment);
        return Ok(());
    }

    if let Some(Command::Workload { command }) = &cli.command {
        return workload_cli::run(command);
    }

    if let Some(Command::Broker { command }) = &cli.command {
        return broker_cli::run(command, cli.env.as_deref());
    }

    if let Some(Command::Access(args)) = &cli.command {
        return access_workflow::run(args);
    }

    if let Some(Command::Session { command }) = &cli.command {
        return agent_session_cli::run(command, cli.env.as_deref());
    }

    if let Some(Command::Agent { command }) = &cli.command {
        return agent_setup::run(command);
    }

    // Task declaration inspection and policy checks use project files only. Handle
    // them before opening local state or the keychain, so they cannot prompt or initialise secret data.
    if let Some(Command::Task { command }) = &cli.command {
        match command {
            TaskCommand::Ls { json } => {
                let cwd = std::env::current_dir().map_err(|error| Error::Io(error.to_string()))?;
                let (_, manifest) = sotto_cli::agent_tasks::TaskManifest::discover(&cwd)?;
                let mut tasks = manifest.tasks().to_vec();
                tasks.sort_by(|a, b| a.name().cmp(b.name()));
                if *json {
                    let records: Vec<_> = tasks
                        .iter()
                        .map(|task| {
                            serde_json::json!({
                                "name": task.name(),
                                "description": task.description(),
                                "environments": task.environments(),
                            })
                        })
                        .collect();
                    println!("{}", to_json(&records)?);
                    return Ok(());
                }
                for task in &tasks {
                    println!("{}: {}", task.name(), task.description());
                    println!("  environments: {}", task.environments().join(", "));
                }
                return Ok(());
            }
            TaskCommand::Show { name } => {
                let cwd = std::env::current_dir().map_err(|error| Error::Io(error.to_string()))?;
                let (project_root, manifest) =
                    sotto_cli::agent_tasks::TaskManifest::discover(&cwd)?;
                let task = manifest
                    .tasks()
                    .iter()
                    .find(|task| task.name() == name)
                    .ok_or_else(|| Error::NotFound(format!("agent task `{name}`")))?;
                print_task_declaration(task, &project_root);
                return Ok(());
            }
            TaskCommand::Diff { before, after } => {
                let read = |path: &Path| {
                    let text = std::fs::read_to_string(path).map_err(|error| {
                        Error::Io(format!("reading {}: {error}", path.display()))
                    })?;
                    sotto_cli::agent_tasks::TaskManifest::parse(path, &text)
                };
                let changes = read(before)?.diff(&read(after)?);
                if changes.is_empty() {
                    println!("No task changes.");
                } else {
                    for change in changes {
                        println!("{change}");
                    }
                }
                return Ok(());
            }
            TaskCommand::Validate { show_path } => {
                let cwd = std::env::current_dir().map_err(|error| Error::Io(error.to_string()))?;
                let (project_root, manifest) =
                    sotto_cli::agent_tasks::TaskManifest::discover(&cwd)?;
                let count = manifest.tasks().len();
                let noun = if count == 1 { "task" } else { "tasks" };
                if *show_path {
                    println!(
                        "valid: {count} {noun} ({})",
                        project_root
                            .join(sotto_cli::agent_tasks::TASKS_FILE)
                            .display()
                    );
                } else {
                    println!("valid: {count} {noun}");
                }
                return Ok(());
            }
            TaskCommand::Policy { policy, json } => {
                return check_task_policy(policy.as_deref(), *json);
            }
            _ => {}
        }
    }

    // Session approvals also need the current unlock identifier from the keychain.
    if let Some(Command::Task { command }) = &cli.command {
        match command {
            TaskCommand::Approve { name } => {
                let environment = cli.env.as_deref().ok_or_else(|| {
                    Error::MissingArgument(
                        "missing required option --env <ENVIRONMENT> for task approval".into(),
                    )
                })?;
                return approve_task(name, environment);
            }
            TaskCommand::Approvals { name, json } => {
                return list_task_approvals(name.as_deref(), cli.env.as_deref(), *json);
            }
            TaskCommand::History {
                name,
                limit,
                source,
                session,
                min_duration_ms,
                failure_summary,
                json,
            } => {
                return task_history(
                    name.as_deref(),
                    cli.env.as_deref(),
                    *limit as usize,
                    *failure_summary,
                    *json,
                    sotto_cli::agent_history::HistoryFilter {
                        source: source.as_deref(),
                        session_id: session.as_deref(),
                        min_duration_ms: *min_duration_ms,
                    },
                );
            }
            TaskCommand::Revoke { name } => {
                let environment = cli.env.as_deref().ok_or_else(|| {
                    Error::MissingArgument(
                        "missing required option --env <ENVIRONMENT> for task revocation".into(),
                    )
                })?;
                return revoke_task_approval(name, environment);
            }
            TaskCommand::Check {
                name,
                json,
                session,
            } => {
                return check_task_cli(name, cli.env.as_deref(), *json, session.clone());
            }
            TaskCommand::Run {
                name,
                json: true,
                session,
            } => {
                return run_task_json(name, cli.env.as_deref(), session.clone());
            }
            TaskCommand::Run { json: false, .. } => {
                cli.env.as_deref().ok_or_else(|| {
                    Error::MissingArgument(
                        "missing required option --env <ENVIRONMENT> for task execution".into(),
                    )
                })?;
            }
            TaskCommand::Ls { .. }
            | TaskCommand::Show { .. }
            | TaskCommand::Diff { .. }
            | TaskCommand::Validate { .. }
            | TaskCommand::Policy { .. } => {}
        }
    }

    // Machine mode: with SOTTO_TOKEN set, `run`/`export` decrypt entirely in memory - no store,
    // keychain, config, or password. This is the CI path, so it returns before theme
    // resolution: machine output is never styled and must not depend on the config file.
    // `check` takes this path only on request: without --machine it stays a local check, so a
    // token left in a developer's shell cannot change which environment it compares.
    if let Some(Command::Check(args)) = &cli.command {
        if args.machine {
            return args.run_machine(
                &std::env::current_dir()?,
                cli.env.as_deref(),
                std::env::var("SOTTO_TOKEN").ok(),
                remote::config::server_url_override(None),
                io::stdin().lock(),
                io::stdout(),
            );
        }
    }
    if let Ok(token) = std::env::var("SOTTO_TOKEN") {
        match &cli.command {
            Some(Command::Run { args }) => return machine_run(&token, args.clone()),
            Some(Command::Export {
                format,
                reveal,
                cloud: None,
            }) => return machine_export(&token, *format, *reveal),
            _ => {} // every other command proceeds as a normal session
        }
    }

    // Theme resolution degrades gracefully: an undeterminable data dir or an
    // unreadable/corrupt config only means "no saved preference" (the nord default),
    // never a startup failure for a purely cosmetic choice.
    let config_path = sotto_cli::paths::config_path().ok();
    let themes_dir = sotto_cli::paths::themes_path().ok();
    let theme = sotto_cli::theme::resolve_theme(
        cli.theme.as_deref(),
        config_path.as_deref(),
        themes_dir.as_deref(),
        cli.plain,
    );

    // An unknown requested name falls back to `nord` inside `resolve_theme`; say so rather
    // than silently restyling (stderr, so machine-readable stdout is unaffected). This lookup
    // degrades like the one in `resolve_theme`: an unreadable config is "no preference".
    let configured_theme = config_path.as_deref().and_then(|p| {
        remote::config::GlobalConfig::load_from(p)
            .ok()
            .flatten()
            .and_then(|c| c.theme)
    });
    let env_theme = std::env::var(sotto_cli::theme::THEME_ENV).ok();
    if let Some(requested) = sotto_cli::theme::pick_theme_name(
        cli.theme.as_deref(),
        env_theme.as_deref(),
        configured_theme.as_deref(),
    ) {
        if !theme.name.eq_ignore_ascii_case(requested) {
            eprintln!(
                "warning: unknown theme `{requested}`; falling back to `{}`",
                theme.name
            );
        }
    }

    // Theme commands need neither the store nor the keychain.
    if let Some(Command::Theme { command }) = &cli.command {
        let config_path = sotto_cli::paths::config_path()?;
        let themes_dir = sotto_cli::paths::themes_path()?;
        return theme_command(command.as_ref(), &theme, &config_path, &themes_dir);
    }

    // Bare sotto in a non-interactive environment prints help to stderr and exits 2,
    // without creating the data directory or opening the store.
    if cli.command.is_none() && !prompts::can_prompt() {
        let mut cmd = Cli::command();
        let _ = cmd.write_help(&mut std::io::stderr());
        eprintln!();
        std::process::exit(2);
    }

    if let Some(Command::Mcp {
        session,
        worker_file,
    }) = &cli.command
    {
        return run_mcp_server(session.as_deref(), worker_file.as_deref());
    }

    if let Some(Command::Check(args)) = &cli.command {
        return args.run(
            &std::env::current_dir()?,
            cli.env.as_deref(),
            &sotto_cli::paths::store_path()?,
            &OsKeychain::new(KEYCHAIN_SERVICE),
            io::stdin().lock(),
            io::stdout(),
        );
    }

    let store_path = sotto_cli::paths::store_path()?;
    if let Some(parent) = store_path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| Error::Io(format!("creating {}: {e}", parent.display())))?;
    }
    let store = Store::open(&store_path)?;
    let keychain = OsKeychain::new(KEYCHAIN_SERVICE);
    let app = App::new(&store, &keychain);
    let cwd = std::env::current_dir().map_err(|e| Error::Io(e.to_string()))?;

    let command = match cli.command {
        Some(cmd) => cmd,
        None => {
            let config = effective_config(&cwd, cli.env.as_deref())?;
            ensure_unlocked(&store, &keychain)?;
            return tui::run(&app, &store, &config, &theme);
        }
    };

    match command {
        Command::Init { name, org } => init(&store, &keychain, &cwd, name, org),
        Command::Org { command } => org_command(&store, &keychain, command),
        Command::Grant { user_id } => {
            let config = effective_config(&cwd, cli.env.as_deref())?;
            ensure_unlocked(&store, &keychain)?;
            grant_env(&store, &keychain, &config, &user_id)
        }
        Command::Rotate => {
            let config = effective_config(&cwd, cli.env.as_deref())?;
            ensure_unlocked(&store, &keychain)?;
            rotate_active(&store, &keychain, &config)
        }
        Command::Token { command } => {
            let config = effective_config(&cwd, cli.env.as_deref())?;
            token_command(&store, &keychain, &config, command)
        }
        Command::Clone {
            project_id,
            env_id,
            as_name,
            name,
            org,
        } => {
            ensure_unlocked(&store, &keychain)?;
            clone_env(
                &store,
                &keychain,
                &cwd,
                &project_id,
                &env_id,
                name.as_deref(),
                as_name.as_deref(),
                org.as_deref(),
            )
        }
        Command::Login { server, web } => login(&keychain, server.as_deref(), web.as_deref()),
        Command::Logout => {
            remote::auth::clear_session(&keychain)?;
            eprintln!("logged out");
            Ok(())
        }
        Command::Cloud { command } => match command {
            CloudCommand::Status { json } => cloud_status(&keychain, json),
        },
        Command::Share {
            name,
            views,
            expire,
            passphrase,
            copy,
            no_copy,
        } => {
            prompts::preflight_secret_name(name.as_deref())?;
            let config = effective_config(&cwd, cli.env.as_deref())?;
            ensure_unlocked(&store, &keychain)?;
            let name = match name {
                Some(name) => name,
                None => match prompts::select_secret_key(&app, &config, &theme)? {
                    Some(name) => name,
                    None => {
                        eprintln!("aborted");
                        return Ok(());
                    }
                },
            };
            let can_prompt = prompts::can_prompt();
            let views = match views {
                Some(views) => views,
                None if can_prompt => match prompts::prompt_share_views(&theme)? {
                    Some(views) => views,
                    None => {
                        eprintln!("aborted");
                        return Ok(());
                    }
                },
                None => 1,
            };
            let expire = match expire {
                Some(expire) => Some(expire),
                None if can_prompt => match prompts::prompt_share_lifetime(&theme)? {
                    Some(expire) => expire,
                    None => {
                        eprintln!("aborted");
                        return Ok(());
                    }
                },
                None => None,
            };
            share(
                &app,
                &keychain,
                &config,
                &name,
                ShareCommandOptions {
                    views,
                    expire,
                    passphrase,
                    copy,
                    no_copy,
                },
            )
        }
        Command::Shares { command } => match command {
            SharesCommand::Ls { json } => list_shares(&keychain, json),
            SharesCommand::Revoke { token } => revoke_share(&keychain, &token),
        },
        Command::Push => {
            let config = effective_config(&cwd, cli.env.as_deref())?;
            ensure_unlocked(&store, &keychain)?;
            let master = session::current_master_key(&keychain)?.ok_or(Error::Locked)?;
            let client = sync_client(&keychain)?;
            let revision = {
                let _spinner = sotto_cli::feedback::spinner("Pushing...");
                remote::sync::push(&client, &store, master.as_bytes(), &config)?
            };
            eprintln!(
                "pushed {}/{} - revision {revision}",
                config.project, config.environment
            );
            Ok(())
        }
        Command::Pull => {
            let config = effective_config(&cwd, cli.env.as_deref())?;
            let client = sync_client(&keychain)?;
            let revision = {
                let _spinner = sotto_cli::feedback::spinner("Pulling...");
                remote::sync::pull(&client, &store, &config)?
            };
            eprintln!(
                "pulled {}/{} - revision {revision}",
                config.project, config.environment
            );
            Ok(())
        }
        Command::Setup => setup(&store, &keychain, &cwd),
        Command::Reset { yes } => reset(&store, &keychain, yes),
        Command::Unlock => {
            ensure_unlocked(&store, &keychain)?;
            eprintln!("unlocked");
            Ok(())
        }
        Command::Lock => {
            session::lock(&keychain)?;
            eprintln!("locked");
            Ok(())
        }
        Command::Task { command } => match command {
            TaskCommand::Ls { .. }
            | TaskCommand::Show { .. }
            | TaskCommand::Diff { .. }
            | TaskCommand::Validate { .. }
            | TaskCommand::Policy { .. }
            | TaskCommand::Approve { .. }
            | TaskCommand::Approvals { .. }
            | TaskCommand::History { .. }
            | TaskCommand::Revoke { .. }
            | TaskCommand::Check { .. }
            | TaskCommand::Run { json: true, .. } => {
                unreachable!("task commands are handled before store init")
            }
            TaskCommand::Run {
                name,
                json: false,
                session,
            } => run_approved_task_cli(
                &app,
                &cwd,
                &name,
                session,
                cli.env.as_deref().ok_or_else(|| {
                    Error::MissingArgument(
                        "missing required option --env <ENVIRONMENT> for task execution".into(),
                    )
                })?,
            ),
        },
        Command::Workload { .. } => unreachable!("workload runs before store init"),
        Command::Broker { .. } => unreachable!("broker runs before store init"),
        Command::Access(_) => unreachable!("Access reads run before store init"),
        Command::Session { .. } => unreachable!("sessions run before store init"),
        Command::Agent { .. } => unreachable!("agent setup runs before store init"),
        Command::Mcp { .. } => Err(Error::Input(
            "MCP server must start before local command setup".into(),
        )),
        Command::Status { json } => status(&app, &cwd, json, &theme),
        Command::Set { name, value, stdin } => {
            let config = effective_config(&cwd, cli.env.as_deref())?;
            ensure_unlocked(&store, &keychain)?;
            let mut value = read_value(value, stdin)?;
            let result = app.set(&config, &name, &value);
            value.zeroize();
            result?;
            eprintln!("set {name} ({}/{})", config.project, config.environment);
            Ok(())
        }
        Command::Get {
            name,
            reveal,
            copy,
            no_copy,
            at_version,
        } => {
            if at_version.is_some() && name.is_none() {
                return Err(Error::Input(
                    "--at-version needs a secret name; it cannot use the picker".into(),
                ));
            }
            if no_copy && !reveal && io::stdout().is_terminal() {
                return Err(Error::Input(
                    "refusing to print a secret to a terminal; use --reveal or pipe the output"
                        .into(),
                ));
            }
            prompts::preflight_secret_name(name.as_deref())?;
            let config = effective_config(&cwd, cli.env.as_deref())?;
            ensure_unlocked(&store, &keychain)?;
            let is_interactive = name.is_none();
            let name = match name {
                Some(name) => name,
                None => match prompts::select_secret_key(&app, &config, &theme)? {
                    Some(name) => name,
                    None => {
                        eprintln!("aborted");
                        return Ok(());
                    }
                },
            };
            let mut value = match at_version {
                Some(version) => local_version(&app, &config, &name, version)?,
                None => app.get(&config, &name)?,
            };
            let automatic_copy = is_interactive
                && !reveal
                && !no_copy
                && !copy
                && io::stdout().is_terminal()
                && !sotto_cli::theme::ci_enabled(std::env::var("CI").ok().as_deref());
            let result = if copy || automatic_copy {
                match std::str::from_utf8(&value) {
                    Ok(text) => match clipboard::copy(text) {
                        Ok(()) => {
                            eprintln!(
                                "Copied to clipboard; will attempt to clear after 45 seconds."
                            );
                            Ok(())
                        }
                        Err(err) if automatic_copy => {
                            eprintln!("warning: could not copy to clipboard: {err}");
                            write_value(&value, reveal)
                        }
                        Err(err) => Err(err),
                    },
                    Err(_) => Err(Error::Input("clipboard requires valid UTF-8 text".into())),
                }
            } else {
                write_value(&value, reveal)
            };
            value.zeroize();
            result
        }
        Command::Ls { json } => {
            let config = effective_config(&cwd, cli.env.as_deref())?;
            ensure_unlocked(&store, &keychain)?;
            let names = app.list(&config)?;
            if json {
                println!("{}", to_json(&names)?);
            } else {
                for name in names {
                    println!("{name}");
                }
            }
            Ok(())
        }
        Command::Rm { name, yes } => {
            prompts::preflight_secret_name(name.as_deref())?;
            let config = effective_config(&cwd, cli.env.as_deref())?;
            ensure_unlocked(&store, &keychain)?;
            let name = match name {
                Some(name) => name,
                None => match prompts::select_secret_key(&app, &config, &theme)? {
                    Some(name) => name,
                    None => {
                        eprintln!("aborted");
                        return Ok(());
                    }
                },
            };
            if !yes && prompts::can_prompt() && !prompts::confirm_removal(&name, &theme)? {
                eprintln!("aborted");
                return Ok(());
            }
            app.remove(&config, &name)?;
            eprintln!("removed {name}");
            Ok(())
        }
        Command::History { name, reveal, json } => {
            let config = effective_config(&cwd, cli.env.as_deref())?;
            ensure_unlocked(&store, &keychain)?;
            history(&store, &keychain, &config, &name, reveal, json)
        }
        Command::Rollback { name, version } => {
            let config = effective_config(&cwd, cli.env.as_deref())?;
            ensure_unlocked(&store, &keychain)?;
            rollback(&store, &keychain, &config, &name, version)
        }
        Command::Run { args } => {
            let config = effective_config(&cwd, cli.env.as_deref())?;
            ensure_unlocked(&store, &keychain)?;
            run_injected(&app, &config, args)
        }
        Command::Export {
            format,
            reveal,
            cloud,
        } => {
            if let Some(path) = cloud {
                cloud_export(&keychain, &path)
            } else {
                let config = effective_config(&cwd, cli.env.as_deref())?;
                ensure_unlocked(&store, &keychain)?;
                export_secrets(&app, &config, format, reveal)
            }
        }
        Command::Import {
            file,
            cloud,
            dry_run,
        } => {
            if cloud {
                cloud_import(&store, &keychain, &file)
            } else {
                let config = effective_config(&cwd, cli.env.as_deref())?;
                ensure_unlocked(&store, &keychain)?;
                if dry_run {
                    preview_dotenv_import(&app, &config, &file, &mut io::stdout().lock())
                } else {
                    import_dotenv(&app, &config, &file)
                }
            }
        }
        Command::Env { command } => match command {
            EnvCommand::Current => unreachable!("env current is handled before store init"),
            EnvCommand::Ls { json } => {
                let config = effective_config(&cwd, cli.env.as_deref())?;
                let environments = app.env_list(&config)?;
                if json {
                    println!("{}", env_list_json(&environments, &config.environment)?);
                } else {
                    for env in environments {
                        let marker = if env == config.environment {
                            theme.marker()
                        } else {
                            " ".to_string()
                        };
                        println!("{marker} {env}");
                    }
                }
                Ok(())
            }
            EnvCommand::Use { name } => env_use(&store, &cwd, name, &theme),
            EnvCommand::Diff {
                left,
                right,
                differences_only,
                reveal,
                summary_only,
            } => {
                let config = effective_config(&cwd, cli.env.as_deref())?;
                ensure_unlocked(&store, &keychain)?;
                env_diff(
                    &app,
                    &config,
                    &left,
                    &right,
                    reveal,
                    differences_only,
                    summary_only,
                )
            }
            EnvCommand::Copy {
                src,
                dst,
                confirm,
                only,
            } => {
                let config = effective_config(&cwd, cli.env.as_deref())?;
                ensure_unlocked(&store, &keychain)?;
                env_copy(&app, &config, &src, &dst, confirm, only.as_deref())
            }
            EnvCommand::Template { prefix } => {
                let config = effective_config(&cwd, cli.env.as_deref())?;
                ensure_unlocked(&store, &keychain)?;
                let names = app.list(&config)?;
                print!("{}", env_template(&names, prefix.as_deref())?);
                Ok(())
            }
            EnvCommand::Locate { name } => {
                let config = effective_config(&cwd, cli.env.as_deref())?;
                ensure_unlocked(&store, &keychain)?;
                let rows = app.env_locate(&config, &name)?;
                print!("{}", render_env_locations(&rows));
                Ok(())
            }
        },
        Command::Completions { .. } => unreachable!("completions are handled before store init"),
        Command::Theme { .. } => unreachable!("theme commands are handled before store init"),
        Command::DataDir => unreachable!("data-dir is handled before store init"),
        Command::Check(_) => unreachable!("check opens the store read-only"),
    }
}

/// Prints `dir` on its own line. On Unix the raw bytes are written, so a path that is not valid
/// UTF-8 is reproduced exactly instead of being lossily converted.
fn print_data_dir(dir: &Path) -> Result<()> {
    #[cfg(unix)]
    let mut line = dir.as_os_str().as_bytes().to_vec();
    #[cfg(not(unix))]
    let mut line = dir.display().to_string().into_bytes();
    line.push(b'\n');
    let mut stdout = io::stdout().lock();
    stdout
        .write_all(&line)
        .and_then(|()| stdout.flush())
        .map_err(|error| Error::Io(error.to_string()))
}

fn run_approved_task_cli(
    app: &App,
    cwd: &Path,
    task_name: &str,
    session: Option<String>,
    environment: &str,
) -> Result<()> {
    let (_, discovered_root) = Config::discover(cwd)?;
    let project_root = std::fs::canonicalize(&discovered_root)
        .map_err(|error| Error::Io(format!("resolving project root: {error}")))?;
    let mut approvals = open_task_approval_store(&project_root)?;
    if let Some(id) = session {
        approvals = approvals.with_agent_session(id);
    }
    let (runtime, receiver) = task_runtime()?;
    let _guard = runtime.enter();
    let run = agent_runner::run_with_confirmation(
        app,
        &approvals,
        cwd,
        task_name,
        environment,
        receiver,
        Some(confirm_task),
    )
    .map_err(|failure| failure.error)?;
    let outcome = runtime.block_on(run)?;
    match outcome.status {
        TaskRunStatus::Completed => {
            eprintln!("{}", outcome.summary());
            Ok(())
        }
        _ => Err(Error::Input(outcome.summary())),
    }
}

fn task_runtime() -> Result<(tokio::runtime::Runtime, tokio::sync::watch::Receiver<bool>)> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| Error::Io(format!("starting task runtime: {error}")))?;
    let (signal_sender, receiver) = tokio::sync::watch::channel(false);
    runtime.spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            let _ = signal_sender.send(true);
        }
    });
    Ok((runtime, receiver))
}

fn task_preflight_context(
    session: Option<String>,
    environment: Option<&str>,
) -> std::result::Result<(&str, PathBuf, ApprovalStore), TaskRunFailure> {
    let environment = environment
        .filter(|value| !value.is_empty())
        .ok_or_else(|| TaskRunFailure {
            reason: TaskRunReason::EnvironmentRequired,
            error: Error::MissingArgument("task requires an explicit --env <ENVIRONMENT>".into()),
        })?;
    let project_error = |error| TaskRunFailure {
        reason: TaskRunReason::ProjectUnavailable,
        error,
    };
    let cwd = std::env::current_dir().map_err(|error| project_error(error.into()))?;
    let (_, root) = Config::discover(&cwd).map_err(project_error)?;
    let root = root
        .canonicalize()
        .map_err(|error| project_error(error.into()))?;
    let approvals = open_task_approval_store(&root).map_err(|error| TaskRunFailure {
        reason: TaskRunReason::ApprovalUnavailable,
        error,
    })?;
    let approvals = match session {
        Some(id) => approvals.with_agent_session(id),
        None => approvals,
    };
    Ok((environment, cwd, approvals))
}

fn check_task_policy(policy: Option<&Path>, json: bool) -> Result<()> {
    use sotto_cli::agent_tasks::{TaskManifest, TASKS_FILE};

    let cwd = std::env::current_dir()
        .map_err(|_| Error::Io("could not determine the invocation directory".into()))?;
    let (_, root) = Config::discover(&cwd)
        .map_err(|_| Error::Input("could not discover a valid Sotto project".into()))?;
    let manifest_path = root.join(TASKS_FILE);
    let contents = std::fs::read_to_string(&manifest_path)
        .map_err(|_| Error::Io("could not read sotto.tasks.toml".into()))?;
    let manifest = TaskManifest::parse(&manifest_path, &contents)
        .map_err(|_| Error::Input("invalid sotto.tasks.toml".into()))?;
    let path = match policy {
        Some(path) => cwd.join(path),
        None => root.join(sotto_cli::agent_policy::POLICY_FILE),
    };
    let report = sotto_cli::agent_policy::check(&manifest, &path)?;

    if json {
        let output = to_json(&report)
            .map_err(|_| Error::Io("could not serialise the task policy report".into()))?;
        println!("{output}");
    } else if report.passed {
        println!("All declared tasks comply with the policy.");
    } else {
        for violation in &report.violations {
            println!("Task {} violates {}", violation.task, violation.rule);
        }
    }

    if report.passed {
        Ok(())
    } else {
        Err(Error::Input("task policy check failed".into()))
    }
}

fn check_task_cli(
    name: &str,
    environment: Option<&str>,
    json: bool,
    session: Option<String>,
) -> Result<()> {
    let checked = task_preflight_context(session, environment).and_then(|(env, cwd, approvals)| {
        agent_runner::preflight(&approvals, &cwd, name, env)?;
        Ok(env)
    });
    match checked {
        Ok(env) if json => print_task_result(name, Some(env), "ready", None, None),
        Ok(env) => {
            println!("task {name:?} has a current approval for environment {env:?}");
            Ok(())
        }
        Err(failure) => {
            if json {
                print_task_result(
                    name,
                    environment,
                    "blocked",
                    Some(failure.reason.as_str()),
                    None,
                )?;
            }
            Err(failure.error)
        }
    }
}

fn run_task_json(name: &str, environment: Option<&str>, session: Option<String>) -> Result<()> {
    let (env, cwd, approvals) = match task_preflight_context(session, environment) {
        Ok(context) => context,
        Err(failure) => {
            print_task_result(
                name,
                environment,
                "blocked",
                Some(failure.reason.as_str()),
                None,
            )?;
            return Err(failure.error);
        }
    };
    let open_store = || {
        let path = sotto_cli::paths::store_path()?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        Store::open(&path)
    };
    let outcome = (|| {
        let store = open_store().map_err(|error| ("secret_store_unavailable", error))?;
        let keychain = OsKeychain::new(KEYCHAIN_SERVICE);
        let app = App::new(&store, &keychain);
        let (runtime, receiver) = task_runtime().map_err(|error| ("runtime_unavailable", error))?;
        let _guard = runtime.enter();
        let run =
            agent_runner::run_approved_task_typed(&app, &approvals, &cwd, name, env, receiver)
                .map_err(|failure| (failure.reason.as_str(), failure.error))?;
        runtime
            .block_on(run)
            .map_err(|error| ("execution_failed", error))
    })();

    match outcome {
        Ok(outcome) => {
            let completed = outcome.status == TaskRunStatus::Completed;
            let status = outcome.status.as_str();
            print_task_result(
                name,
                environment,
                status,
                (!completed).then_some(status),
                Some(&outcome),
            )?;
            if completed {
                Ok(())
            } else {
                Err(Error::Input(outcome.summary()))
            }
        }
        Err((reason, error)) => {
            print_task_result(name, environment, "blocked", Some(reason), None)?;
            Err(error)
        }
    }
}

fn print_task_result(
    name: &str,
    environment: Option<&str>,
    status: &str,
    reason: Option<&str>,
    outcome: Option<&agent_runner::TaskRunOutcome>,
) -> Result<()> {
    let mut result = serde_json::json!({
        "task": name,
        "environment": environment,
        "status": status,
        "reason": reason,
        "exit_code": outcome.and_then(|run| run.exit_code),
    });
    if let Some(report) = outcome.and_then(|run| run.test_summary.as_ref()) {
        result["test_summary"] = serde_json::json!(report);
    }
    println!("{}", to_json(&result)?);
    Ok(())
}

fn run_mcp_server(session: Option<&str>, worker_file: Option<&Path>) -> Result<()> {
    let cwd = std::env::current_dir().map_err(|error| Error::Io(error.to_string()))?;
    let (config, discovered_root) = Config::discover(&cwd)?;
    let project_root = std::fs::canonicalize(&discovered_root)
        .map_err(|error| Error::Io(format!("resolving project root: {error}")))?;
    let worker_id = worker_file
        .map(|path| mcp_worker_file::read_id(path, &project_root))
        .transpose()?;
    // Fail startup before creating local Sotto state if the project's task declaration is
    // missing or invalid. The server reloads it for listing and the runner revalidates on launch.
    sotto_cli::agent_tasks::TaskManifest::load_from(&project_root)?;
    let mut approvals = open_task_approval_store(&project_root)?;
    if let Some(id) = worker_id.as_deref().or(session) {
        let root_key = sotto_cli::agent_approvals::project_root_key(&project_root);
        let active = approvals.active_session(&config.project_id, &root_key, id)?;
        if worker_id.is_some() && active.parent_id.is_none() {
            return Err(Error::Input(
                "Worker file must identify a delegated session".into(),
            ));
        }
        approvals = approvals.with_agent_session(id.to_owned());
    }

    let store_path = sotto_cli::paths::store_path()?;
    if let Some(parent) = store_path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| Error::Io(format!("creating {}: {error}", parent.display())))?;
    }
    let store = Store::open(&store_path)?;
    let keychain = OsKeychain::new(KEYCHAIN_SERVICE);

    // MCP does not need the machine token, unlock password, or secret key from its parent
    // environment. Unlock must have happened separately and is read from the OS keychain.
    for name in ["SOTTO_TOKEN", "SOTTO_PASSWORD", "SOTTO_SECRET_KEY"] {
        std::env::remove_var(name);
    }

    let server =
        sotto_cli::agent_mcp::SottoMcpServer::new(project_root, store, keychain, approvals);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| Error::Io(format!("starting MCP runtime: {error}")))?;
    runtime.block_on(sotto_cli::agent_mcp::serve_stdio(server))
}

fn print_task_home(task: &TaskDeclaration) {
    if task.ephemeral_home() {
        println!(
            "Ephemeral home: fresh home, configuration, cache and temporary directories per run"
        );
    }
}

fn print_task_declaration(task: &TaskDeclaration, project_root: &Path) {
    println!("Task: {:?}", task.name());
    println!("Description: {}", task.description());
    println!("Executable: {:?}", task.executable());
    if task.args().is_empty() {
        println!("Arguments: (none)");
    } else {
        for (index, argument) in task.args().iter().enumerate() {
            println!("Argument {index}: {argument:?}");
        }
    }
    println!(
        "Working directory: {:?}",
        task.working_directory(project_root)
    );
    print_task_home(task);
    let timeout = task
        .timeout_seconds()
        .unwrap_or(sotto_cli::agent_tasks::DEFAULT_TASK_TIMEOUT_SECONDS);
    println!("Execution timeout: {timeout} seconds");
    println!("Environments: {}", task.environments().join(", "));
    println!("Approval mode: {}", task.approval_mode().as_str());
}

fn confirm_task(
    config: &Config,
    project_root: &Path,
    task: &TaskDeclaration,
    resolved_executable: &Path,
) -> Result<bool> {
    if !prompts::can_prompt() {
        return Err(Error::MissingArgument(
            "task confirmation requires an interactive terminal".into(),
        ));
    }
    println!("Review this task before approving it:");
    let environment = &config.environment;
    if task.test_summary() {
        println!("Test summary: share recognised counts from stdout or stderr and elapsed time");
    }
    println!("Approval mode: {}", task.approval_mode().as_str());

    println!("Project identity: {:?}", config.project_id);
    println!("Project root: {:?}", project_root);
    println!("Task: {:?}", task.name());
    println!("Description: {}", task.description());
    println!("Resolved executable: {resolved_executable:?}");
    if task.args().is_empty() {
        println!("Arguments: (none)");
    } else {
        for (index, argument) in task.args().iter().enumerate() {
            println!("Argument {index}: {argument:?}");
        }
    }
    println!(
        "Working directory: {:?}",
        task.working_directory(project_root)
    );
    println!("Sotto environment: {environment:?}");
    match task.secret_names() {
        Some(names) => println!("Selected secret names: {names:?}"),
        None => println!("Selected secrets: all in this environment"),
    }
    println!("Inherit parent environment: {}", task.inherit_environment());
    print_task_home(task);
    let timeout = task
        .timeout_seconds()
        .unwrap_or(sotto_cli::agent_tasks::DEFAULT_TASK_TIMEOUT_SECONDS);
    println!("Execution timeout: {timeout} seconds");
    println!(
        "Trust warning: Sotto is not a sandbox. Current project code can disclose any secrets and parent variables it receives."
    );

    let question = if task.approval_mode() == ApprovalMode::AlwaysAsk {
        "Run this task now?"
    } else {
        "Approve this task and environment?"
    };
    let confirmed = match Confirm::new(question).with_default(false).prompt() {
        Ok(confirmed) => confirmed,
        Err(
            inquire::InquireError::OperationCanceled | inquire::InquireError::OperationInterrupted,
        ) => false,
        Err(error) => return Err(Error::Input(format!("approval prompt failed: {error}"))),
    };
    Ok(confirmed)
}

fn approve_task(name: &str, environment: &str) -> Result<()> {
    if !prompts::can_prompt() {
        return Err(Error::MissingArgument(
            "task approval requires an interactive terminal; no approval was recorded".into(),
        ));
    }

    let cwd = std::env::current_dir().map_err(|error| Error::Io(error.to_string()))?;
    let (mut config, project_root) = Config::discover(&cwd)?;
    let project_root = std::fs::canonicalize(&project_root)
        .map_err(|error| Error::Io(format!("resolving project root: {error}")))?;
    let project_root_key = sotto_cli::agent_approvals::project_root_key(&project_root);
    let manifest = sotto_cli::agent_tasks::TaskManifest::load_from(&project_root)?;
    let task = manifest
        .tasks()
        .iter()
        .find(|task| task.name() == name)
        .ok_or_else(|| Error::NotFound(format!("agent task `{name}`")))?;
    if !task
        .environments()
        .iter()
        .any(|allowed| allowed == environment)
    {
        return Err(Error::Input(format!(
            "task `{name}` does not allow environment {environment:?}"
        )));
    }

    config.environment = environment.to_owned();
    let mode = task.approval_mode();
    if mode == ApprovalMode::AlwaysAsk {
        return Err(Error::Input(
            "always-ask tasks require confirmation during `sotto task run` in a local terminal"
                .into(),
        ));
    }
    let resolved_executable = task.resolve_executable(&project_root)?;
    let id = if mode == ApprovalMode::Session {
        Some(session::unlock_id(&OsKeychain::new(KEYCHAIN_SERVICE))?)
    } else {
        None
    };
    let confirmed = confirm_task(&config, &project_root, task, &resolved_executable)?;
    if !confirmed {
        eprintln!("approval cancelled");
        return Ok(());
    }

    let declaration_fingerprint = manifest.fingerprint_for(name)?;
    let fingerprint = sotto_cli::agent_approvals::approval_fingerprint(
        &declaration_fingerprint,
        &resolved_executable,
    )?;
    let mut approvals = open_task_approval_store(&project_root)?;
    if let Some(id) = id {
        approvals.approve_session(
            &config.project_id,
            &project_root_key,
            name,
            environment,
            &session_fingerprint(&fingerprint, id),
            || {
                if session::unlock_id(&OsKeychain::new(KEYCHAIN_SERVICE))? != id {
                    return Err(Error::Input(
                        "unlock session changed during approval; review the task again".into(),
                    ));
                }
                Ok(())
            },
        )?;
    } else {
        approvals.approve(
            &config.project_id,
            &project_root_key,
            name,
            environment,
            &fingerprint,
        )?;
    }
    eprintln!("approved task {name:?} for environment {environment:?}");
    Ok(())
}

fn list_task_approvals(name: Option<&str>, environment: Option<&str>, json: bool) -> Result<()> {
    if environment.is_some_and(str::is_empty) {
        return Err(Error::Input(
            "task approval environment filter must not be empty".into(),
        ));
    }
    let cwd = std::env::current_dir().map_err(|error| Error::Io(error.to_string()))?;
    let (config, project_root) = Config::discover(&cwd)?;
    let project_root = std::fs::canonicalize(&project_root)
        .map_err(|error| Error::Io(format!("resolving project root: {error}")))?;
    let project_root_key = sotto_cli::agent_approvals::project_root_key(&project_root);
    let approvals = open_task_approval_store(&project_root)?;
    let rows = approvals.list(&config.project_id, &project_root_key)?;
    let rows = rows
        .into_iter()
        .filter(|approval| name.is_none_or(|name| approval.task_name == name))
        .filter(|approval| environment.is_none_or(|env| approval.environment == env))
        .collect::<Vec<_>>();
    if json {
        let records: Vec<_> = rows
            .iter()
            .map(|approval| {
                serde_json::json!({
                    "task": approval.task_name,
                    "environment": approval.environment,
                })
            })
            .collect();
        println!("{}", to_json(&records)?);
        return Ok(());
    }
    if rows.is_empty() {
        if name.is_some() {
            println!("no task approvals match the filters");
        } else {
            println!("no task approvals for this project");
        }
        return Ok(());
    }
    for approval in rows {
        println!("{:?} --env {:?}", approval.task_name, approval.environment);
    }
    Ok(())
}

fn format_task_history_timestamp(finished_at_ms: i64) -> Result<String> {
    let timestamp =
        time::OffsetDateTime::from_unix_timestamp_nanos(i128::from(finished_at_ms) * 1_000_000)
            .map_err(|error| Error::Store(format!("formatting task completion time: {error}")))?;
    let format = time::format_description::parse_borrowed::<3>(
        "[year]-[month]-[day]T[hour]:[minute]:[second].[subsecond digits:3]Z",
    )
    .map_err(|error| Error::Store(format!("formatting task completion time: {error}")))?;
    timestamp
        .format(&format)
        .map_err(|error| Error::Store(format!("formatting task completion time: {error}")))
}

fn parse_history_session(session: &str) -> std::result::Result<String, &'static str> {
    if uuid::Uuid::parse_str(session).is_ok_and(|id| id.to_string() == session) {
        Ok(session.to_owned())
    } else {
        Err("session must be a canonical UUID")
    }
}

fn task_history(
    name: Option<&str>,
    environment: Option<&str>,
    limit: usize,
    failure_summary: bool,
    json: bool,
    filter: sotto_cli::agent_history::HistoryFilter<'_>,
) -> Result<()> {
    let (config, root) = Config::discover(&std::env::current_dir()?)?;
    let root = root.canonicalize()?;
    let data = sotto_cli::paths::data_dir()?;
    ensure_approval_data_dir_outside_project(&data, &root)?;
    let rows = sotto_cli::agent_history::list_filtered(
        &data,
        &config.project_id,
        &sotto_cli::agent_approvals::project_root_key(&root),
        name,
        environment,
        limit,
        filter,
    )?;
    if failure_summary {
        return print_task_failure_summary(&rows, json);
    }
    if json {
        println!("{}", to_json(&rows)?);
    } else if rows.is_empty() {
        eprintln!("No matching task runs.");
    } else {
        for row in rows {
            println!(
                "{}  {:?}  {:?}  {:?}  {} ms  exit {}  source {:?}  session {:?}",
                format_task_history_timestamp(row.finished_at_ms)?,
                row.task_name,
                row.environment,
                row.status,
                row.duration_ms,
                row.exit_code
                    .map_or_else(|| "-".to_owned(), |code| code.to_string()),
                row.source.as_deref().unwrap_or("unknown"),
                row.session_id.as_deref().unwrap_or("unknown"),
            );
        }
    }
    Ok(())
}

fn print_task_failure_summary(
    rows: &[sotto_cli::agent_history::HistoryEntry],
    json: bool,
) -> Result<()> {
    let summary = sotto_cli::agent_history::summarise_failures(rows);
    if json {
        println!("{}", to_json(&summary)?);
        return Ok(());
    }

    let run_label = if summary.examined == 1 { "run" } else { "runs" };
    println!("Examined {} {run_label}.", summary.examined);
    if summary.examined == 0 {
        println!("No matching task runs.");
    } else if summary.groups.is_empty() {
        println!("No failures in the examined task runs.");
    } else {
        for group in summary.groups {
            println!(
                "{:?}  {:?}  failed {}  timed out {}  could not start {}  wait failed {}  latest failure {}",
                group.task_name,
                group.environment,
                group.failed,
                group.timed_out,
                group.could_not_start,
                group.wait_failed,
                format_task_history_timestamp(group.latest_failure_at_ms)?,
            );
        }
    }
    Ok(())
}

fn revoke_task_approval(name: &str, environment: &str) -> Result<()> {
    let cwd = std::env::current_dir().map_err(|error| Error::Io(error.to_string()))?;
    let (config, project_root) = Config::discover(&cwd)?;
    let project_root = std::fs::canonicalize(&project_root)
        .map_err(|error| Error::Io(format!("resolving project root: {error}")))?;
    let project_root_key = sotto_cli::agent_approvals::project_root_key(&project_root);
    let approvals = open_task_approval_store(&project_root)?;
    if approvals.revoke(&config.project_id, &project_root_key, name, environment)? {
        eprintln!("revoked approval for task {name:?} and environment {environment:?}");
    } else {
        eprintln!("no approval found for task {name:?} and environment {environment:?}");
    }
    Ok(())
}

fn open_task_approval_store(
    project_root: &Path,
) -> Result<sotto_cli::agent_approvals::ApprovalStore> {
    sotto_cli::agent_approvals::ApprovalStore::open(&approval_data_dir(project_root)?)
}

fn approval_data_dir(project_root: &Path) -> Result<std::path::PathBuf> {
    let data_dir = sotto_cli::paths::data_dir()?;
    ensure_approval_data_dir_outside_project(&data_dir, project_root)?;
    std::fs::create_dir_all(&data_dir)
        .map_err(|error| Error::Io(format!("creating {}: {error}", data_dir.display())))?;
    let data_dir = std::fs::canonicalize(&data_dir)
        .map_err(|error| Error::Io(format!("resolving approval data directory: {error}")))?;
    ensure_approval_data_dir_outside_project(&data_dir, project_root)?;
    Ok(data_dir)
}

fn ensure_approval_data_dir_outside_project(data_dir: &Path, project_root: &Path) -> Result<()> {
    let resolved = resolve_path_with_missing_tail(data_dir)?;
    if resolved.starts_with(project_root) {
        return Err(Error::Input(
            "task approvals must be stored outside the project checkout; change SOTTO_DATA_DIR"
                .into(),
        ));
    }
    Ok(())
}

/// Resolve existing path components (including symlinks) without creating a missing tail.
fn resolve_path_with_missing_tail(path: &Path) -> Result<PathBuf> {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|error| Error::Io(format!("resolving current directory: {error}")))?
            .join(path)
    };

    let mut resolved = PathBuf::new();
    let mut has_missing_component = false;
    for component in absolute.components() {
        match component {
            std::path::Component::Prefix(prefix) => resolved.push(prefix.as_os_str()),
            std::path::Component::RootDir => resolved.push(component.as_os_str()),
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                resolved.pop();
                if has_missing_component {
                    match std::fs::canonicalize(&resolved) {
                        Ok(canonical) => {
                            resolved = canonical;
                            has_missing_component = false;
                        }
                        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                        Err(error) => {
                            return Err(Error::Io(format!(
                                "resolving approval data directory {}: {error}",
                                resolved.display()
                            )))
                        }
                    }
                }
            }
            std::path::Component::Normal(name) if has_missing_component => resolved.push(name),
            std::path::Component::Normal(name) => {
                let candidate = resolved.join(name);
                match std::fs::canonicalize(&candidate) {
                    Ok(canonical) => resolved = canonical,
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                        resolved = candidate;
                        has_missing_component = true;
                    }
                    Err(error) => {
                        return Err(Error::Io(format!(
                            "resolving approval data directory {}: {error}",
                            candidate.display()
                        )))
                    }
                }
            }
        }
    }
    match std::fs::canonicalize(&resolved) {
        Ok(canonical) => Ok(canonical),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(resolved),
        Err(error) => Err(Error::Io(format!(
            "resolving approval data directory {}: {error}",
            resolved.display()
        ))),
    }
}

fn init(
    store: &Store,
    keychain: &dyn Keychain,
    cwd: &Path,
    name: Option<String>,
    org: Option<String>,
) -> Result<()> {
    if cwd.join(config::CONFIG_FILE).exists() {
        return Err(Error::Input(format!(
            "{} already exists in this directory",
            config::CONFIG_FILE
        )));
    }

    if store.get_identity()?.is_none() {
        let mut password = read_new_password()?;
        let kit = {
            let _spinner = sotto_cli::feedback::spinner("Deriving key...");
            session::init(store, keychain, &password, SESSION_TTL)
        };
        password.zeroize();
        let kit = kit?;
        eprintln!();
        eprintln!("  Save your Emergency Kit - these cannot be recovered:");
        eprintln!("    Secret Key:   {}", kit.secret_key);
        eprintln!("    Recovery Key: {}", kit.recovery_key);
        eprintln!();
    } else {
        ensure_unlocked(store, keychain)?;
    }

    let master = session::current_master_key(keychain)?.ok_or(Error::Locked)?;
    let keypair = session::account_keypair(store, &master)?;
    let project_name = name.unwrap_or_else(|| {
        cwd.file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "project".to_string())
    });
    let project = Vault::create_project(store, &keypair, &project_name)?;
    let config = Config {
        project_id: project.id,
        project: project_name,
        environment: "dev".to_string(),
        org_id: org,
    };
    config.save_to(cwd)?;
    match &config.org_id {
        Some(org) => eprintln!(
            "initialised `{}` ({}) in organisation {org}",
            config.project, config.environment
        ),
        None => eprintln!("initialised `{}` ({})", config.project, config.environment),
    }
    Ok(())
}

/// Organisation management: create/list orgs, invite members, list members.
fn org_command(store: &Store, keychain: &dyn Keychain, command: OrgCommand) -> Result<()> {
    let client = sync_client(keychain)?;
    match command {
        OrgCommand::Create { name } => {
            ensure_unlocked(store, keychain)?;
            let master = session::current_master_key(keychain)?.ok_or(Error::Locked)?;
            let keypair = session::account_keypair(store, &master)?;
            let id = remote::team::create_org(&client, &keypair, &name)?;
            eprintln!("created organisation `{name}`");
            println!("{id}");
            Ok(())
        }
        OrgCommand::Ls => {
            ensure_unlocked(store, keychain)?;
            let master = session::current_master_key(keychain)?.ok_or(Error::Locked)?;
            let keypair = session::account_keypair(store, &master)?;
            for org in remote::team::list_orgs(&client, &keypair)? {
                println!("{}  {}  ({})", org.id, org.name, org.role);
            }
            Ok(())
        }
        OrgCommand::Invite { org_id, email } => {
            // Inviting also grants the invitee the org key (sealed to their public key), so the
            // caller must be unlocked to open their own copy.
            ensure_unlocked(store, keychain)?;
            let master = session::current_master_key(keychain)?.ok_or(Error::Locked)?;
            let keypair = session::account_keypair(store, &master)?;
            let invited = remote::team::invite(&client, &keypair, &org_id, &email)?;
            let keys = if invited.public_key.is_some() {
                "ready to receive shares"
            } else {
                "no account keys yet - they must log in and set up before you can share"
            };
            eprintln!("invited {email} - {keys}");
            println!("{}", invited.user_id);
            Ok(())
        }
        OrgCommand::Members { org_id, json } => {
            let members = remote::team::members(&client, &org_id)?;
            if json {
                println!("{}", org_members_json(&members)?);
                return Ok(());
            }
            for m in members {
                let keys = if m.public_key.is_some() {
                    "keys"
                } else {
                    "no-keys"
                };
                println!("{}  ({})  [{keys}]", m.user_id, m.role);
            }
            Ok(())
        }
        OrgCommand::Remove { org_id, user_id } => {
            ensure_unlocked(store, keychain)?;
            let master = session::current_master_key(keychain)?.ok_or(Error::Locked)?;
            let keypair = session::account_keypair(store, &master)?;
            let report = remote::team::remove_member(&client, &keypair, &org_id, &user_id)?;
            // Each rotated environment already dropped the member's grant during rotation;
            // `grants_deleted` counts only the rows the final DELETE removed, so the total
            // is what the member actually lost.
            let grants_revoked = report.rotated.len() + report.grants_deleted as usize;
            eprintln!(
                "removed {user_id}; rotated {} environment(s), revoked {} grant(s)",
                report.rotated.len(),
                grants_revoked,
            );
            if !report.orphaned.is_empty() {
                eprintln!(
                    "warning: {user_id} was the only member holding environment(s) {}; they were not re-keyed, and no remaining member holds a grant to them",
                    report.orphaned.join(", ")
                );
            }
            for token in &report.revoked_tokens {
                eprintln!(
                    "revoked machine token `{}` ({}) in environment {}; recreate it if the team still needs it",
                    token.name, token.token_id, token.env_id,
                );
            }
            Ok(())
        }
        OrgCommand::Plan { org_id } => {
            let plan = remote::SyncApi::org_entitlements(&client, &org_id)?;
            println!("tier:      {}", plan.tier);
            println!("effective: {}", plan.effective_tier);
            if let Some(ends) = plan.trial_ends_at {
                println!("trial:     ends {ends}");
            }
            match plan.limits {
                Some(l) => println!(
                    "limits:    {} members, {} org project(s)",
                    l.max_members, l.max_org_projects
                ),
                None => println!("limits:    none (Team)"),
            }
            Ok(())
        }
        OrgCommand::Audit { org_id, limit } => {
            for ev in remote::SyncApi::org_audit(&client, &org_id, limit)? {
                let target = ev
                    .target
                    .map(|t| format!("  target={t}"))
                    .unwrap_or_default();
                let env = ev.env_id.map(|e| format!("  env={e}")).unwrap_or_default();
                let detail = ev.detail.map(|d| format!("  ({d})")).unwrap_or_default();
                println!(
                    "{}  {}  {}{target}{env}{detail}",
                    ev.at, ev.action, ev.actor
                );
            }
            Ok(())
        }
    }
}

/// Machine-token management for the active environment.
fn token_command(
    store: &Store,
    keychain: &dyn Keychain,
    config: &Config,
    command: TokenCommand,
) -> Result<()> {
    let client = sync_client(keychain)?;
    let env = store
        .get_environment(&config.project_id, &config.environment)?
        .ok_or_else(|| Error::NotFound(format!("environment `{}`", config.environment)))?;
    match command {
        TokenCommand::Create {
            name,
            expires_in_days,
        } => {
            ensure_unlocked(store, keychain)?;
            let master = session::current_master_key(keychain)?.ok_or(Error::Locked)?;
            let keypair = session::account_keypair(store, &master)?;
            let issued = remote::team::create_machine_token(
                &client,
                store,
                &keypair,
                config,
                &name,
                expires_in_days,
            )?;
            let expiry = issued
                .expires_at
                .map(|at| format!(", expires {}", at.escape_debug()))
                .unwrap_or_default();
            eprintln!(
                "machine token `{name}` for {}/{}{expiry} - save it now; it is never shown again:",
                config.project, config.environment
            );
            println!("{}", issued.token);
            Ok(())
        }
        TokenCommand::Ls { json } => {
            let tokens = remote::SyncApi::list_machine_tokens(&client, &env.id)?;
            if json {
                println!("{}", machine_token_list_json(&tokens)?);
                return Ok(());
            }
            for t in tokens {
                let expiry = t
                    .expiry_label()
                    .map(|label| format!("  {label}"))
                    .unwrap_or_default();
                println!(
                    "{}  {}  {}  accountable: {}{expiry}",
                    t.token_id,
                    t.name,
                    t.created_by.as_deref().unwrap_or("(unknown creator)"),
                    t.beneficiary_id
                        .as_deref()
                        .unwrap_or("(ambiguous beneficiary)")
                );
            }
            Ok(())
        }
        TokenCommand::Revoke { token_id } => {
            remote::SyncApi::revoke_machine_token(&client, &env.id, &token_id)?;
            eprintln!("revoked {token_id}; run `sotto rotate` to also re-key the environment");
            Ok(())
        }
    }
}

/// Rotate the active environment's vault key, then pull to adopt the new key locally.
fn rotate_active(store: &Store, keychain: &dyn Keychain, config: &Config) -> Result<()> {
    let org_id = config.org_id.as_deref().ok_or_else(|| {
        Error::Input("rotation only applies to environments in an organisation".into())
    })?;
    let env = store
        .get_environment(&config.project_id, &config.environment)?
        .ok_or_else(|| Error::NotFound(format!("environment `{}`", config.environment)))?;
    let master = session::current_master_key(keychain)?.ok_or(Error::Locked)?;
    let keypair = session::account_keypair(store, &master)?;
    let client = sync_client(keychain)?;
    match remote::team::rotate_env(&client, &keypair, org_id, &env.id, None)? {
        Some(rev) => {
            // Adopt the new key + rewrapped data keys into the local store.
            remote::sync::pull(&client, store, config)?;
            eprintln!(
                "rotated {}/{} - revision {rev}",
                config.project, config.environment
            );
            Ok(())
        }
        None => Err(Error::Input(
            "you don't have a grant to this environment, so you can't rotate it".into(),
        )),
    }
}

/// Share the active environment with an org member: reseal its vault key to them and upload it.
fn grant_env(store: &Store, keychain: &dyn Keychain, config: &Config, user_id: &str) -> Result<()> {
    let org_id = config.org_id.as_deref().ok_or_else(|| {
        Error::Input(
            "this project is not in an organisation; create one with `sotto org create` and \
             `sotto init --org <id>`"
                .into(),
        )
    })?;
    let master = session::current_master_key(keychain)?.ok_or(Error::Locked)?;
    let keypair = session::account_keypair(store, &master)?;
    let client = sync_client(keychain)?;
    let env_id = remote::team::share_env(&client, store, &keypair, org_id, user_id, config)?;
    eprintln!(
        "shared {}/{} with {user_id}; they can clone it with:",
        config.project, config.environment
    );
    println!("sotto clone {} {env_id} --org {org_id}", config.project_id);
    Ok(())
}

/// Clone a shared environment into the current directory: fetch our grant, reconstruct it, and pull.
#[allow(clippy::too_many_arguments)]
fn clone_env(
    store: &Store,
    keychain: &dyn Keychain,
    cwd: &Path,
    project_id: &str,
    env_id: &str,
    project_label: Option<&str>,
    env_label: Option<&str>,
    org_id: Option<&str>,
) -> Result<()> {
    if cwd.join(config::CONFIG_FILE).exists() {
        return Err(Error::Input(format!(
            "{} already exists in this directory",
            config::CONFIG_FILE
        )));
    }
    let master = session::current_master_key(keychain)?.ok_or(Error::Locked)?;
    let keypair = session::account_keypair(store, &master)?;
    let client = sync_client(keychain)?;
    let config = remote::team::clone_env(
        &client,
        store,
        &keypair,
        project_id,
        env_id,
        project_label,
        env_label,
        org_id,
    )?;
    config.save_to(cwd)?;
    eprintln!("cloned into `{}` ({})", config.project, config.environment);
    Ok(())
}

/// Set up this device from the server: reconstruct the identity from the Emergency Kit + downloaded
/// account, recreate the project/environments, and pull the active environment's secrets.
fn setup(store: &Store, keychain: &dyn Keychain, cwd: &Path) -> Result<()> {
    if store.get_identity()?.is_some() {
        return Err(Error::AlreadyInitialized);
    }
    let (config, _dir) = Config::discover(cwd)?;
    let client = sync_client(keychain)?;
    let bundle = {
        let _spinner = sotto_cli::feedback::spinner("Downloading account...");
        remote::SyncApi::get_account(&client)?.ok_or_else(|| {
            Error::Input(
                "no account on the server; run `sotto init` then `sotto push` on your first device"
                    .into(),
            )
        })?
    };

    let mut secret_key = read_secret_key()?;
    let mut password = read_password("Master password: ")?;
    let result = {
        let _spinner = sotto_cli::feedback::spinner("Deriving key...");
        remote::sync::restore_account(
            store,
            keychain,
            &bundle,
            &secret_key,
            &password,
            SESSION_TTL,
        )
    };
    secret_key.zeroize();
    password.zeroize();
    result?;

    let master = session::current_master_key(keychain)?.ok_or(Error::Locked)?;
    let revision = {
        let _spinner = sotto_cli::feedback::spinner("Pulling environments...");
        remote::sync::pull_environments(&client, store, master.as_bytes(), &config)?;
        remote::sync::pull(&client, store, &config)?
    };
    eprintln!(
        "set up {} ({}) from the server - revision {revision}",
        config.project, config.environment
    );
    Ok(())
}

/// Reset the account with fresh keys (the lost-Emergency-Kit path): generate a new identity
/// locally, replace the server-side account material, and print the new kit. Everything encrypted
/// under the old keys - local personal data included - becomes permanently unreadable.
fn reset(store: &Store, keychain: &dyn Keychain, yes: bool) -> Result<()> {
    // Require a working login first, so we don't destroy local state and then fail to upload.
    let client = sync_client(keychain)?;

    if !yes {
        eprintln!("This PERMANENTLY discards your account keys. Secrets encrypted under them");
        eprintln!("(including local personal projects) become unreadable, and org admins must");
        eprintln!("re-grant your shared environments.");
        eprint!("Type `reset` to continue: ");
        io::stderr().flush().ok();
        let mut line = String::new();
        io::stdin()
            .read_line(&mut line)
            .map_err(|e| Error::Io(e.to_string()))?;
        if line.trim() != "reset" {
            return Err(Error::Input("reset aborted".into()));
        }
    }

    let mut password = read_new_password()?;
    let kit = {
        let _spinner = sotto_cli::feedback::spinner("Deriving key...");
        session::reinit(store, keychain, &password, SESSION_TTL)
    };
    password.zeroize();
    let kit = kit?;

    // Upload the fresh material; the server also drops our now-dead env grants.
    let material = sotto_cli::account::material(store)?;
    remote::SyncApi::reset_account(
        &client,
        &remote::api::AccountBundle {
            public_key: remote::api::b64encode(&material.public_key),
            enc_private_keys: remote::api::b64encode(&material.enc_private_keys),
            kdf_params: remote::api::b64encode(&material.kdf_params),
            recovery_blob: remote::api::b64encode(&material.recovery_blob),
        },
    )?;

    eprintln!();
    eprintln!("  Account reset. Save your NEW Emergency Kit - the old one is void:");
    eprintln!("    Secret Key:   {}", kit.secret_key);
    eprintln!("    Recovery Key: {}", kit.recovery_key);
    eprintln!();
    eprintln!("  Ask your org admins to re-share environments with you (`sotto grant`).");
    Ok(())
}

/// Read the secret key from `SOTTO_SECRET_KEY` or a hidden prompt, returning its decoded bytes.
fn read_secret_key() -> Result<Vec<u8>> {
    let input = if let Ok(value) = std::env::var("SOTTO_SECRET_KEY") {
        value
    } else {
        eprint!("Secret Key (SK1-…): ");
        io::stderr().flush().ok();
        rpassword::read_password().map_err(|e| Error::Io(e.to_string()))?
    };
    sotto_core::format::decode_key("SK", 1, input.trim())
        .map_err(|_| Error::Input("invalid Secret Key".into()))
}

fn cloud_export(keychain: &dyn Keychain, path: &Path) -> Result<()> {
    let client = sync_client(keychain)?;
    let bundle = {
        let _spinner = sotto_cli::feedback::spinner("Downloading encrypted Cloud export...");
        remote::export::download(&client)?
    };
    remote::export::write(&bundle, path)?;
    eprintln!("wrote encrypted Cloud export to `{}`", path.display());
    Ok(())
}

fn cloud_import(store: &Store, keychain: &dyn Keychain, path: &Path) -> Result<()> {
    if store.get_identity()?.is_some() {
        return Err(Error::AlreadyInitialized);
    }
    let bundle = remote::export::read(path)?;
    let mut secret_key = read_secret_key()?;
    let mut password = read_password("Master password: ")?;
    let result = {
        let _spinner = sotto_cli::feedback::spinner("Restoring encrypted Cloud export...");
        remote::export::restore(
            store,
            keychain,
            &bundle,
            &secret_key,
            &password,
            SESSION_TTL,
        )
    };
    secret_key.zeroize();
    password.zeroize();
    result?;
    eprintln!("restored encrypted Cloud export; choose a project and environment locally");
    Ok(())
}

/// Build an authenticated sync client from the configured server URL + stored session token.
fn sync_client(keychain: &dyn Keychain) -> Result<remote::HttpClient> {
    let config_path = sotto_cli::paths::config_path()?;
    let server = remote::config::server_url(None, &config_path)?;
    let token = remote::auth::current_session(keychain)?
        .ok_or_else(|| Error::Input("not logged in; run `sotto login`".into()))?;
    Ok(remote::HttpClient::new(server, token))
}

/// Show Cloud capability and eligibility information without unlocking local state or opening a
/// browser. Missing endpoints are deliberately rendered as an older-server message so the
/// command remains useful while a self-hosted instance is upgraded.
fn cloud_status(keychain: &dyn Keychain, json: bool) -> Result<()> {
    let config_path = sotto_cli::paths::config_path()?;
    let server = remote::config::server_url(None, &config_path)?;
    let web_base = remote::config::web_base(&config_path)?;
    let client = sync_client(keychain)?;
    let server_info = client.server_info()?;
    let eligibility = client.eligibility()?;
    let billing_url = billing_handoff_url(eligibility.as_ref(), &web_base);

    if json {
        let value = serde_json::json!({
            "server": server,
            "billing_url": billing_url,
            "server_info": server_info,
            "eligibility": eligibility,
        });
        println!("{}", to_json(&value)?);
        return Ok(());
    }

    println!("server: {server}");
    match server_info {
        Some(info) => {
            println!("deployment: {}", info.deployment_mode);
            println!("entitlement model: {}", info.entitlement_model);
        }
        None => println!("server capability discovery unavailable (older server)"),
    }
    match eligibility {
        Some(view) => {
            println!("eligibility model: {}", view.model);
            println!("eligibility: {}", view.state);
            println!("billing available: {}", view.billing_available);
            println!(
                "actions: setup={} billing={} export={} revoke={}",
                view.actions.setup, view.actions.billing, view.actions.export, view.actions.revoke
            );
            if !view.next_actions.is_empty() {
                println!("next actions: {}", view.next_actions.join(", "));
            }
            if let Some(url) = billing_url {
                println!("billing url: {url}");
            }
            if let Some(epoch) = view.paid_through_epoch {
                println!("paid through: {epoch}");
            }
            if let Some(epoch) = view.recovery_until_epoch {
                println!("recovery until: {epoch}");
            }
            if let Some(epoch) = view.export_until_epoch {
                println!("export until: {epoch}");
            }
        }
        None => println!("account eligibility unavailable (older server)"),
    }
    Ok(())
}

fn billing_handoff_url(
    eligibility: Option<&remote::api::EligibilityView>,
    web_base: &str,
) -> Option<String> {
    if !eligibility.is_some_and(|view| view.billing_available) {
        return None;
    }
    let parsed = reqwest::Url::parse(web_base).ok()?;
    if !matches!(parsed.scheme(), "http" | "https")
        || parsed.host_str().is_none()
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.query().is_some()
        || parsed.fragment().is_some()
    {
        return None;
    }
    Some(format!("{}/cloud", web_base.trim_end_matches('/')))
}

fn list_shares(keychain: &dyn Keychain, json: bool) -> Result<()> {
    let client = sync_client(keychain)?;
    let list = remote::SyncApi::list_shares(&client)?;
    if json {
        println!("{}", to_json(&list)?);
        return Ok(());
    }

    println!("active free links: {}", list.active_free_count);
    if list.links.is_empty() {
        println!("no share links");
        return Ok(());
    }
    for link in list.links {
        let expiry = link
            .expires_at
            .as_deref()
            .map(|value| format!("expires {value}"))
            .unwrap_or_else(|| "no expiry".into());
        let revoked = link
            .revoked_at
            .as_deref()
            .map(|value| format!(", revoked {value}"))
            .unwrap_or_default();
        println!(
            "{}  class={}  views={}/{}  {expiry}{revoked}",
            link.token, link.share_class, link.view_count, link.max_views
        );
    }
    Ok(())
}

fn revoke_share(keychain: &dyn Keychain, token: &str) -> Result<()> {
    let token = token.trim();
    if token.is_empty() {
        return Err(Error::Input("share token must not be empty".into()));
    }
    let client = sync_client(keychain)?;
    remote::SyncApi::revoke_share(&client, token)?;
    eprintln!("revoked share {token}");
    Ok(())
}

/// Log in to the sync server via the loopback OAuth flow, then persist the session + server URL.
fn login(
    keychain: &dyn Keychain,
    server_override: Option<&str>,
    web_override: Option<&str>,
) -> Result<()> {
    let config_path = sotto_cli::paths::config_path()?;
    let server = remote::config::server_url(server_override, &config_path)?;
    let token = remote::auth::authorize(&server)?;

    // Verify the session works before persisting anything.
    let client = remote::HttpClient::new(server.clone(), token.clone());
    let me = remote::SyncApi::me(&client)?;
    let _writer = remote::config::GlobalConfig::writer(&config_path)?;

    // Preserve a previously configured web URL and theme unless this login overrides it.
    let existing = remote::config::GlobalConfig::load_from(&config_path)?;
    if let Some(prev) = existing.as_ref().and_then(|c| c.last_user_id.clone()) {
        // An unexpected account here is the visible signal of a planted login (S-10): warn
        // loudly, but continue - switching accounts on purpose must keep working.
        if prev != me.user_id {
            eprintln!(
                "WARNING: the previous login here was user {prev}, but this login is user {}. \
                 If you did not switch accounts, do not push any secrets and investigate before continuing.",
                me.user_id
            );
        }
    }
    let _login_guard = remote::auth::store_login(keychain, &server, &me.user_id, &token)?;
    login_config(existing.as_ref(), server.clone(), web_override, &me.user_id)
        .save_to(&config_path)?;
    eprintln!("logged in to {server} (user {})", me.user_id);
    Ok(())
}

/// Build the config `login` persists: the verified server URL, the new `--web` origin or the
/// kept one, whatever theme was already saved, and the freshly authenticated user id. Login must
/// never reset the user's theme.
fn login_config(
    existing: Option<&remote::config::GlobalConfig>,
    server: String,
    web_override: Option<&str>,
    user_id: &str,
) -> remote::config::GlobalConfig {
    let (existing_web, existing_theme) = existing
        .map(|c| (c.web_url.clone(), c.theme.clone()))
        .unwrap_or((None, None));
    remote::config::GlobalConfig {
        server_url: Some(server),
        web_url: web_override
            .map(|w| w.trim_end_matches('/').to_string())
            .or(existing_web),
        theme: existing_theme,
        last_user_id: Some(user_id.to_string()),
    }
}

/// Seal a secret, upload it as a share link, and print the link (the fragment key never leaves).
struct ShareCommandOptions {
    views: i32,
    expire: Option<i64>,
    passphrase: bool,
    copy: bool,
    no_copy: bool,
}

fn share(
    app: &App,
    keychain: &dyn Keychain,
    config: &Config,
    name: &str,
    command: ShareCommandOptions,
) -> Result<()> {
    let mut value = Zeroizing::new(app.get(config, name)?);
    let client = sync_client(keychain)?;
    let web_base = remote::config::web_base(&sotto_cli::paths::config_path()?)?;

    let passphrase = if command.passphrase {
        Some(read_share_passphrase()?)
    } else {
        None
    };
    let opts = remote::share::ShareOptions {
        max_views: command.views,
        ttl_seconds: command.expire,
        passphrase,
    };
    let result = {
        let _spinner = sotto_cli::feedback::spinner("Creating share...");
        remote::share::create(&client, &web_base, &value, &opts)
    };
    value.zeroize();
    if let Some(mut passphrase) = opts.passphrase {
        passphrase.zeroize();
    }
    let mut link = result?;

    eprintln!(
        "share link ({}/{}) - burns after {} view(s):",
        config.project, config.environment, command.views
    );
    println!("{link}");
    let automatic_copy = !command.no_copy
        && !command.copy
        && io::stdin().is_terminal()
        && io::stdout().is_terminal()
        && !sotto_cli::theme::ci_enabled(std::env::var("CI").ok().as_deref());
    let copy_result = if command.copy || automatic_copy {
        match clipboard::copy(&link) {
            Ok(()) => {
                eprintln!("Copied to clipboard; will attempt to clear after 45 seconds.");
                Ok(())
            }
            Err(error) if automatic_copy => {
                eprintln!("warning: could not copy share link: {error}");
                Ok(())
            }
            Err(error) => {
                eprintln!("share created, but copying to clipboard failed: {error}");
                Err(error)
            }
        }
    } else {
        Ok(())
    };
    link.zeroize();
    copy_result
}

/// Read a share passphrase from a hidden prompt (never `SOTTO_PASSWORD`, which is the master).
fn read_share_passphrase() -> Result<Vec<u8>> {
    eprint!("Passphrase for the link: ");
    io::stderr().flush().ok();
    rpassword::read_password()
        .map(String::into_bytes)
        .map_err(|e| Error::Io(e.to_string()))
}

fn theme_command(
    command: Option<&ThemeCommand>,
    current_theme: &sotto_cli::theme::Theme,
    config_path: &Path,
    themes_dir: &Path,
) -> Result<()> {
    match command.unwrap_or(&ThemeCommand::Ls) {
        ThemeCommand::Ls => {
            let themes = sotto_cli::theme::available_themes(Some(themes_dir));
            for t in themes {
                // Swatches paint with each theme's own palette, but styling as a whole is
                // still gated by the resolved theme: piped/`NO_COLOR` output stays plain.
                let t = t.with_active(current_theme.active);
                let is_current = t.name.eq_ignore_ascii_case(&current_theme.name);
                let marker = if is_current {
                    current_theme.marker()
                } else {
                    " ".to_string()
                };
                let padded_name = format!("{:<14}", t.name);
                let styled_name = if is_current {
                    current_theme.bold_accent(&padded_name)
                } else {
                    padded_name
                };
                let sample = format!(
                    "{} {} {} {}",
                    t.accent("accent"),
                    t.success("success"),
                    t.warning("warning"),
                    t.error("error")
                );
                println!("{marker} {styled_name} {sample}");
            }
            Ok(())
        }
        ThemeCommand::Validate { path } => {
            let theme = sotto_cli::theme::parse_theme_file(path)
                .map_err(|e| Error::Input(format!("{}: {e}", path.display())))?;
            println!("{} is a valid theme (name: {})", path.display(), theme.name);
            Ok(())
        }
        ThemeCommand::Current => {
            println!("{}", current_theme.name);
            Ok(())
        }
        ThemeCommand::Set { name } => {
            if let Some(t) = sotto_cli::theme::find_theme(name, Some(themes_dir)) {
                sotto_cli::theme::save_theme_preference(&t.name, config_path)?;
                eprintln!("{}", set_confirmation(&t, current_theme.active));
                Ok(())
            } else {
                Err(Error::Input(format!(
                    "unknown theme `{name}`; run `sotto theme ls` to see available themes"
                )))
            }
        }
    }
}

/// The `theme set` confirmation, painted with the just-set theme's palette (a preview of the
/// new accent) and gated by the resolved theme's styling switch.
fn set_confirmation(set: &sotto_cli::theme::Theme, active: bool) -> String {
    let set = set.clone().with_active(active);
    format!("theme set to {}", set.bold_accent(&set.name))
}

fn status(app: &App, cwd: &Path, json: bool, theme: &sotto_cli::theme::Theme) -> Result<()> {
    // Only an actually-absent config is "no project"; a present-but-invalid or unreadable config
    // is a real error and must not be reported as "none".
    let config = match Config::discover(cwd) {
        Ok((c, _dir)) => Some(c),
        Err(Error::NoConfig(_)) => None,
        Err(e) => return Err(e),
    };
    let status = app.status(config.as_ref())?;
    if json {
        let project = status.project.as_ref().map(
            |(name, environment)| serde_json::json!({ "name": name, "environment": environment }),
        );
        let value = serde_json::json!({
            "initialized": status.initialized,
            "unlocked": status.unlocked,
            "project": project,
        });
        println!("{}", to_json(&value)?);
        return Ok(());
    }
    println!(
        "identity: {}",
        if status.initialized {
            theme.success("set up")
        } else {
            theme.muted("not set up")
        }
    );
    println!(
        "session:  {}",
        if status.unlocked {
            theme.success("unlocked")
        } else {
            theme.muted("locked")
        }
    );
    match status.project {
        Some((project, env)) => println!(
            "project:  {} ({})",
            theme.bold_accent(&project),
            theme.accent(&env)
        ),
        None => println!("project:  none (no {} here)", config::CONFIG_FILE),
    }
    Ok(())
}

/// Show a secret's server-side version history, newest first.
fn history(
    store: &Store,
    keychain: &dyn Keychain,
    config: &Config,
    name: &str,
    reveal: bool,
    json: bool,
) -> Result<()> {
    let master = session::current_master_key(keychain)?.ok_or(Error::Locked)?;
    let keypair = session::account_keypair(store, &master)?;
    let client = sync_client(keychain)?;
    let mut versions = remote::sync::history(&client, store, &keypair, config, name)?;
    if reveal {
        eprintln!("warning: --reveal prints secret values in plaintext");
    }
    let count = versions.len();
    if json {
        println!("{}", history_json(&mut versions)?);
    } else {
        for mut v in versions {
            println!("{}", history_line(v.version, v.value.as_deref(), reveal));
            // Zeroize each decrypted plaintext as soon as it's printed, so the whole history isn't left
            // resident in memory for the rest of the command.
            if let Some(value) = v.value.as_mut() {
                value.zeroize();
            }
        }
    }
    eprintln!(
        "{count} version(s) of {name} ({}/{})",
        config.project, config.environment
    );
    Ok(())
}

/// Restore an old version of a secret as a new version (local until pushed).
fn rollback(
    store: &Store,
    keychain: &dyn Keychain,
    config: &Config,
    name: &str,
    version: i64,
) -> Result<()> {
    let master = session::current_master_key(keychain)?.ok_or(Error::Locked)?;
    let keypair = session::account_keypair(store, &master)?;
    let client = sync_client(keychain)?;
    let len = remote::sync::rollback(&client, store, &keypair, config, name, version)?;
    eprintln!(
        "restored {name} to version {version} ({len} bytes) as a new version; run `sotto push` to sync"
    );
    Ok(())
}

/// Print counts in summary mode or one line per key in row mode.
fn env_diff(
    app: &App,
    config: &Config,
    left: &str,
    right: &str,
    reveal: bool,
    differences_only: bool,
    summary_only: bool,
) -> Result<()> {
    let diff = app.env_diff(config, left, right)?;
    if summary_only {
        println!(
            "{}",
            render_env_diff_counts(diff.iter().map(|entry| entry.status), left, right)
        );
        return Ok(());
    }
    if diff.is_empty() {
        eprintln!("both environments are empty");
        return Ok(());
    }
    if reveal {
        eprintln!("warning: --reveal prints secret values in plaintext");
    }
    let (rows, differing) = render_env_diff_rows(&diff, left, right, reveal, differences_only);
    for row in rows {
        println!("{row}");
    }
    eprintln!("{}", env_diff_summary(diff.len(), differing, left, right));
    Ok(())
}

fn render_env_diff_counts(
    statuses: impl IntoIterator<Item = sotto_cli::commands::DiffStatus>,
    left: &str,
    right: &str,
) -> String {
    use sotto_cli::commands::DiffStatus;

    let (mut equal, mut different, mut only_left, mut only_right) = (0, 0, 0, 0);
    for status in statuses {
        match status {
            DiffStatus::Equal => equal += 1,
            DiffStatus::Differs => different += 1,
            DiffStatus::OnlyLeft => only_left += 1,
            DiffStatus::OnlyRight => only_right += 1,
        }
    }
    format!("Equal: {equal}\nDifferent: {different}\nOnly in {left}: {only_left}\nOnly in {right}: {only_right}")
}

fn render_env_diff_rows(
    diff: &[sotto_cli::commands::DiffEntry],
    left: &str,
    right: &str,
    reveal: bool,
    differences_only: bool,
) -> (Vec<String>, usize) {
    use sotto_cli::commands::DiffStatus;

    let differing = diff
        .iter()
        .filter(|entry| entry.status != DiffStatus::Equal)
        .count();
    let rows = diff
        .iter()
        .filter(|entry| !differences_only || entry.status != DiffStatus::Equal)
        .map(|entry| {
            let marker = match entry.status {
                DiffStatus::Equal => "=",
                DiffStatus::Differs => "!",
                DiffStatus::OnlyLeft => "<",
                DiffStatus::OnlyRight => ">",
            };
            let detail = match entry.status {
                DiffStatus::Equal => String::new(),
                DiffStatus::Differs if reveal => format!(
                    "  {} -> {}",
                    display_secret(entry.left.as_deref().unwrap_or_default()),
                    display_secret(entry.right.as_deref().unwrap_or_default()),
                ),
                DiffStatus::Differs => "  (differs)".into(),
                DiffStatus::OnlyLeft => format!("  (only in {left})"),
                DiffStatus::OnlyRight => format!("  (only in {right})"),
            };
            format!("{marker} {}{detail}", entry.name)
        })
        .collect();
    (rows, differing)
}

fn env_diff_summary(total: usize, differing: usize, left: &str, right: &str) -> String {
    format!("{total} key(s), {differing} difference(s) between {left} and {right}")
}

/// Render (and with --confirm, apply) an environment copy plan.
fn env_copy(
    app: &App,
    config: &Config,
    src: &str,
    dst: &str,
    confirm: bool,
    only: Option<&str>,
) -> Result<()> {
    let plan = app.env_copy(config, src, dst, confirm, only)?;
    for name in &plan.create {
        println!("create {name}");
    }
    for name in &plan.update {
        println!("update {name}");
    }
    let summary = format!(
        "{} to create, {} to update, {} unchanged",
        plan.create.len(),
        plan.update.len(),
        plan.unchanged.len()
    );
    if confirm {
        eprintln!("copied {src} -> {dst}: {summary}");
        eprintln!("run `sotto push --env {dst}` to sync the changes");
    } else {
        eprintln!("dry-run {src} -> {dst}: {summary}");
        eprintln!("nothing written; re-run with --confirm to apply");
    }
    Ok(())
}

fn render_env_locations(rows: &[(String, bool)]) -> String {
    let width = rows
        .iter()
        .map(|(env, _)| env.chars().count())
        .max()
        .unwrap_or(0);
    rows.iter()
        .map(|(env, present)| {
            let status = if *present { "present" } else { "missing" };
            format!("{env:<width$}  {status}\n")
        })
        .collect()
}

/// Render blank dotenv assignments for `names`, sorted, so a starter `.env.example` can be
/// redirected to a file. Only names matching the optional prefix are included. A matching
/// name that the dotenv syntax cannot represent fails before any assignment is written.
fn env_template(names: &[String], prefix: Option<&str>) -> Result<String> {
    let mut sorted: Vec<&str> = names
        .iter()
        .map(String::as_str)
        .filter(|name| prefix.is_none_or(|prefix| name.starts_with(prefix)))
        .collect();
    sorted.sort_unstable();
    for name in &sorted {
        if name.trim() != *name || !dotenv::is_valid_key(name) {
            return Err(Error::Input(format!(
                "cannot write `{name}` as a dotenv name: it must start with a letter or `_`, contain only letters, digits and `_`, and have no surrounding whitespace"
            )));
        }
    }
    let mut rendered = String::new();
    for name in sorted {
        rendered.push_str(name);
        rendered.push_str("=\n");
    }
    Ok(rendered)
}

fn env_use(
    store: &Store,
    cwd: &Path,
    name: Option<String>,
    theme: &sotto_cli::theme::Theme,
) -> Result<()> {
    if name.is_none() && !prompts::can_prompt() {
        return Err(Error::MissingArgument(
            "missing required argument <NAME>; provide an environment name or run in an interactive terminal".into(),
        ));
    }

    let (mut config, dir) = Config::discover(cwd)?;
    let name = match name {
        Some(name) => name,
        None => match prompts::select_environment(store, &config.project_id, theme)? {
            Some(name) => name,
            None => {
                eprintln!("aborted");
                return Ok(());
            }
        },
    };
    if !store
        .list_environments(&config.project_id)?
        .iter()
        .any(|e| e == &name)
    {
        return Err(Error::NotFound(format!("environment `{name}`")));
    }
    config.environment = name.to_string();
    config.save_to(&dir)?;
    eprintln!("active environment: {name}");
    Ok(())
}

fn read_dotenv_pairs(file: &Path) -> Result<Vec<(String, String)>> {
    let text = std::fs::read_to_string(file)
        .map_err(|e| Error::Io(format!("reading {}: {e}", file.display())))?;
    dotenv::parse(&text).map_err(|error| match error {
        Error::Input(message) => Error::Input(format!("{}: {message}", file.display())),
        other => other,
    })
}

/// What an ordinary dotenv import would do for one assignment.
#[derive(Debug, PartialEq, Eq)]
enum ImportAction {
    Add,
    Update,
}

/// Plan an import without writing: for each assignment, in file order, `Update` if the name is
/// already in the environment (or was assigned earlier in the same file), otherwise `Add`.
fn plan_dotenv_import<'a>(
    existing: &[String],
    pairs: &'a [(String, String)],
) -> Vec<(ImportAction, &'a str)> {
    let mut known: std::collections::HashSet<&str> = existing.iter().map(String::as_str).collect();
    pairs
        .iter()
        .map(|(name, _)| {
            let action = if known.insert(name.as_str()) {
                ImportAction::Add
            } else {
                ImportAction::Update
            };
            (action, name.as_str())
        })
        .collect()
}

/// `sotto import --dry-run`: write the target environment and one planned write per assignment.
/// Names only, never values. Parsing happens first, so a malformed file prints no partial plan.
fn preview_dotenv_import(
    app: &App,
    config: &Config,
    file: &Path,
    out: &mut impl io::Write,
) -> Result<()> {
    let pairs = read_dotenv_pairs(file)?;
    let existing = app.list(config)?;
    let mut report = format!("{}\n", config.environment);
    for (action, name) in plan_dotenv_import(&existing, &pairs) {
        let label = match action {
            ImportAction::Add => "add",
            ImportAction::Update => "update",
        };
        report.push_str(&format!("{label:<8}{name}\n"));
    }
    out.write_all(report.as_bytes())
        .and_then(|()| out.flush())
        .map_err(|error| Error::Io(error.to_string()))
}

fn import_dotenv(app: &App, config: &Config, file: &Path) -> Result<()> {
    let pairs = read_dotenv_pairs(file)?;
    let count = pairs.len();
    for (name, value) in pairs {
        app.set(config, &name, value.as_bytes())?;
    }
    eprintln!(
        "imported {count} secret(s) into {} ({})",
        config.project, config.environment
    );
    Ok(())
}

fn to_json<T: serde::Serialize>(value: &T) -> Result<String> {
    serde_json::to_string(value).map_err(|e| Error::Io(e.to_string()))
}

/// Stable machine-readable shape for `sotto env ls --json`.
///
/// Returns a JSON array of `{"name": <str>, "active": <bool>}` objects — one per environment,
/// in the order returned by the store. Stdout contains JSON only; diagnostics stay on stderr.
/// An empty project yields `[]`.
fn env_list_json(environments: &[String], active: &str) -> Result<String> {
    let value: Vec<_> = environments
        .iter()
        .map(|name| serde_json::json!({ "name": name, "active": name == active }))
        .collect();
    to_json(&value)
}

/// Stable machine-readable shape for `sotto org members <org-id> --json`.
///
/// Returns a JSON array of one object per member, in the order the server listed them. Stdout
/// contains JSON only; diagnostics stay on stderr. An organisation with no members yields `[]`.
///
/// ```text
/// [{"user_id":"user-1","role":"admin","has_keys":true},
///  {"user_id":"user-2","role":"member","has_keys":false}]
/// ```
///
/// `has_keys` reports whether the member has an account public key on file, so a script can tell
/// a member who cannot be granted a vault key. The key itself is never serialised.
fn org_members_json(members: &[remote::api::MemberInfo]) -> Result<String> {
    let value: Vec<_> = members
        .iter()
        .map(|m| {
            serde_json::json!({
                "user_id": m.user_id,
                "role": m.role,
                "has_keys": m.public_key.is_some(),
            })
        })
        .collect();
    to_json(&value)
}

/// Stable machine-readable shape for `sotto token ls --json`.
///
/// Returns a JSON array of one object per token, in the order the server listed them. Stdout
/// contains JSON only; diagnostics stay on stderr. No token is emitted for an empty listing.
///
/// ```text
/// [{"token_id":"token-1","name":"ci","created_by":"user-1","beneficiary_id":"user-1",
///   "beneficiary_status":"verified","expires_at":"2026-01-01T00:00:00Z","expires_in_days":14}]
/// ```
///
/// `created_by`, `beneficiary_id` and `beneficiary_status` are `null` when the server does not
/// know them.
///
/// `expires_at` is an RFC 3339 UTC timestamp or `null`, and `expires_in_days` is the whole days
/// until then, rounded down, or `null`. Both are `null` together against a server that predates
/// token expiry, whose tokens never expire. Both are passed through exactly as the server sent
/// them: days come from the server's clock and are never recomputed locally, and `0` means the
/// token expires today rather than an unknown expiry.
fn machine_token_list_json(tokens: &[remote::api::MachineTokenInfo]) -> Result<String> {
    let value: Vec<_> = tokens
        .iter()
        .map(|token| {
            serde_json::json!({
                "token_id": token.token_id,
                "name": token.name,
                "created_by": token.created_by,
                "beneficiary_id": token.beneficiary_id,
                "beneficiary_status": token.beneficiary_status,
                "expires_at": token.expires_at,
                "expires_in_days": token.expires_in_days,
            })
        })
        .collect();
    to_json(&value)
}

fn ensure_unlocked(store: &Store, keychain: &dyn Keychain) -> Result<()> {
    if store.get_identity()?.is_none() {
        return Err(Error::NoIdentity);
    }
    if session::current_master_key(keychain)?.is_some() {
        return Ok(());
    }
    let mut password = read_password("Master password: ")?;
    let _spinner = sotto_cli::feedback::spinner("Deriving key...");
    let result = session::unlock(store, keychain, &password, SESSION_TTL);
    password.zeroize();
    result
}

fn effective_config(cwd: &Path, env_override: Option<&str>) -> Result<Config> {
    let (mut config, _dir) = Config::discover(cwd)?;
    if let Some(env) = env_override {
        config.environment = env.to_string();
    }
    Ok(config)
}

/// Read a password: from `SOTTO_PASSWORD` if set, otherwise a hidden prompt on the terminal.
fn read_password(prompt: &str) -> Result<Vec<u8>> {
    if let Ok(password) = std::env::var("SOTTO_PASSWORD") {
        return Ok(password.into_bytes());
    }
    eprint!("{prompt}");
    io::stderr().flush().ok();
    rpassword::read_password()
        .map(String::into_bytes)
        .map_err(|e| Error::Io(e.to_string()))
}

/// Read a new password with confirmation (or `SOTTO_PASSWORD` for non-interactive setup).
fn read_new_password() -> Result<Vec<u8>> {
    if let Ok(password) = std::env::var("SOTTO_PASSWORD") {
        return Ok(password.into_bytes());
    }
    eprint!("Choose a master password: ");
    io::stderr().flush().ok();
    let first = Zeroizing::new(rpassword::read_password().map_err(|e| Error::Io(e.to_string()))?);
    eprint!("Confirm master password: ");
    io::stderr().flush().ok();
    let second = Zeroizing::new(rpassword::read_password().map_err(|e| Error::Io(e.to_string()))?);
    if first.as_str() != second.as_str() {
        return Err(Error::Input("passwords do not match".to_string()));
    }
    Ok(first.as_bytes().to_vec())
}

/// Read a secret value: inline `--value` (with a warning), `--stdin`, or a hidden prompt.
fn read_value(value: Option<String>, stdin: bool) -> Result<Vec<u8>> {
    if let Some(value) = value {
        eprintln!("warning: --value can leak into shell history; prefer the prompt or --stdin");
        return Ok(value.into_bytes());
    }
    if stdin {
        let mut buf = Vec::new();
        io::stdin()
            .read_to_end(&mut buf)
            .map_err(|e| Error::Io(e.to_string()))?;
        return Ok(buf);
    }
    eprint!("Value: ");
    io::stderr().flush().ok();
    rpassword::read_password()
        .map(String::into_bytes)
        .map_err(|e| Error::Io(e.to_string()))
}

/// Write a secret value to stdout. Refuses a terminal unless `reveal` is set; appends a newline
/// only for human (terminal) output so piped output stays byte-exact.
/// Read one locally retained version without writing a new current version or touching history.
fn local_version(app: &App, config: &Config, name: &str, version: i64) -> Result<Vec<u8>> {
    app.secret_history(config, name)?
        .into_iter()
        .find(|item| item.version == version)
        .and_then(|item| item.value)
        .ok_or_else(|| Error::NotFound(format!("`{name}` has no readable version {version}")))
}

fn write_value(value: &[u8], reveal: bool) -> Result<()> {
    let is_tty = io::stdout().is_terminal();
    if is_tty && !reveal {
        return Err(Error::Input(
            "refusing to print a secret to a terminal; use --reveal or pipe the output".to_string(),
        ));
    }
    let mut out = io::stdout().lock();
    out.write_all(value).map_err(|e| Error::Io(e.to_string()))?;
    if is_tty {
        out.write_all(b"\n").ok();
    }
    out.flush().map_err(|e| Error::Io(e.to_string()))
}

/// Render a secret value for the human `env diff --reveal` view. Secrets are arbitrary bytes (see
/// [`write_value`]), so a raw `from_utf8_lossy` would both collapse distinct non-UTF-8 byte
/// sequences to the same replacement glyph and let embedded control/ANSI sequences move the cursor
/// or forge terminal output. Escape a valid-UTF-8 value (control characters become visible escapes,
/// keeping it on one line) and show non-UTF-8 as unambiguous base64.
fn display_secret(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(text) => text.escape_debug().to_string(),
        Err(_) => format!("base64:{}", STANDARD.encode(bytes)),
    }
}

/// One `history` line. Revealed values are rendered as terminal data (escaped UTF-8, or base64 for
/// non-UTF-8) so a newline or ANSI sequence inside a secret cannot forge the listing; without
/// `--reveal` only the byte count is shown.
fn history_line(version: i64, value: Option<&[u8]>, reveal: bool) -> String {
    match (value, reveal) {
        (Some(value), true) => format!("v{version}  {}", display_secret(value)),
        (Some(value), false) => format!("v{version}  ({} bytes)", value.len()),
        (None, _) => format!("v{version}  (unreadable - run `sotto pull` first)"),
    }
}

/// Stable machine-readable shape for `sotto history --json`.
///
/// Returns metadata only, in newest-first order. Values are zeroized before this function
/// returns; unreadable rows remain present with a null `size_bytes`.
fn history_json(versions: &mut [remote::sync::HistoryVersion]) -> Result<String> {
    let rows: Vec<_> = versions
        .iter_mut()
        .map(|version| {
            let (readable, size_bytes) = match version.value.as_mut() {
                Some(value) => {
                    let size_bytes = value.len();
                    value.zeroize();
                    (true, Some(size_bytes))
                }
                None => (false, None),
            };
            serde_json::json!({
                "version": version.version,
                "readable": readable,
                "size_bytes": size_bytes,
            })
        })
        .collect();
    to_json(&rows)
}

/// Decrypt all secrets as UTF-8 text pairs (for injection/export). Errors on non-UTF-8 values.
fn text_entries(app: &App, config: &Config) -> Result<Vec<(String, String)>> {
    let mut entries = Vec::new();
    for (name, value) in app.entries(config)? {
        let value = String::from_utf8(value).map_err(|_| {
            Error::Input(format!(
                "secret `{name}` is not valid UTF-8; cannot inject or export it as text"
            ))
        })?;
        entries.push((name, value));
    }
    Ok(entries)
}

/// A secret name is usable as an environment variable only if it's a POSIX identifier
/// (`[A-Za-z_][A-Za-z0-9_]*`). Anything looser (spaces, newlines, shell metacharacters like
/// `;` or `$`) is rejected - otherwise it could change the meaning of `export --format shell`
/// output that a user `eval`s or `source`s.
fn validate_env_key(key: &str) -> Result<()> {
    let mut chars = key.chars();
    let valid = matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_');
    if !valid {
        return Err(Error::Input(format!(
            "secret name {key:?} is not a usable environment variable name \
             (expected [A-Za-z_][A-Za-z0-9_]*)"
        )));
    }
    Ok(())
}

/// Run `args[0]` with the environment's secrets overlaid onto the inherited environment.
fn run_injected(app: &App, config: &Config, args: Vec<String>) -> Result<()> {
    run_with_entries(text_entries(app, config)?, args)
}

/// Run `args[0]` with `entries` overlaid onto the inherited environment (both session and machine
/// mode funnel through here).
fn run_with_entries(entries: Vec<(String, String)>, args: Vec<String>) -> Result<()> {
    let (program, rest) = args.split_first().ok_or_else(|| {
        Error::Input("no command given; usage: sotto run -- <cmd> [args…]".to_string())
    })?;

    let mut command = std::process::Command::new(program);
    command.args(rest);
    for (name, value) in &entries {
        validate_env_key(name)?;
        if std::env::var_os(name).is_some() {
            eprintln!("warning: overriding inherited environment variable {name}");
        }
        command.env(name, value);
    }
    exec_or_replace(command, program)
}

/// On Unix, replace this process with the command so signals and the exit code pass through
/// transparently. Elsewhere, spawn it, wait, and propagate its exit code.
#[cfg(unix)]
fn exec_or_replace(mut command: std::process::Command, program: &str) -> Result<()> {
    use std::os::unix::process::CommandExt;
    // `exec` only returns if launching the program fails.
    Err(Error::Io(format!(
        "failed to run `{program}`: {}",
        command.exec()
    )))
}

#[cfg(not(unix))]
fn exec_or_replace(mut command: std::process::Command, program: &str) -> Result<()> {
    let status = command
        .status()
        .map_err(|e| Error::Io(format!("failed to run `{program}`: {e}")))?;
    std::process::exit(status.code().unwrap_or(1));
}

/// Render the environment's secrets in `format`, refusing a terminal unless `reveal` is set.
fn export_secrets(app: &App, config: &Config, format: ExportFormat, reveal: bool) -> Result<()> {
    export_with_entries(text_entries(app, config)?, format, reveal)
}

/// Render `entries` in `format` to stdout (both session and machine mode funnel through here).
fn export_with_entries(
    entries: Vec<(String, String)>,
    format: ExportFormat,
    reveal: bool,
) -> Result<()> {
    if io::stdout().is_terminal() && !reveal {
        return Err(Error::Input(
            "refusing to write secrets to a terminal; redirect to a file or use --reveal"
                .to_string(),
        ));
    }
    // Validate names before rendering: an unsafe name (spaces, newlines, shell metacharacters)
    // would otherwise be emitted verbatim and could alter `--format shell` output that's sourced.
    for (name, _) in &entries {
        validate_env_key(name)?;
    }
    let rendered = export::render(format, &entries);
    eprintln!("warning: export writes secrets in plaintext");
    let mut out = io::stdout().lock();
    out.write_all(rendered.as_bytes())
        .map_err(|e| Error::Io(e.to_string()))?;
    out.flush().map_err(|e| Error::Io(e.to_string()))
}

// --- machine (SOTTO_TOKEN) mode ---

/// Resolve the server URL for machine mode: `SOTTO_SERVER` (the CI-friendly path), else the global
/// config written by `sotto login`. Deliberately no hosted-instance fallback - a token must only
/// ever be sent to a server someone explicitly named.
fn machine_server_url() -> Result<String> {
    let config_path = sotto_cli::paths::config_path()?;
    remote::config::explicit_server_url(None, &config_path)?
        .ok_or_else(|| Error::Input("set SOTTO_SERVER to your sync server URL".into()))
}

/// Fetch + decrypt the token's environment in memory, as UTF-8 text pairs.
fn machine_entries(token: &str) -> Result<Vec<(String, String)>> {
    let token = remote::machine::parse_token(token)?;
    let server = machine_server_url()?;
    let fetched = remote::machine::fetch_entries(&server, &token)?;
    // stderr only, and never an error: a warning must not change what the job does.
    if let Some(warning) = fetched.expiry_warning {
        eprintln!("{warning}");
    }
    let mut entries = Vec::new();
    for (name, value) in fetched.entries {
        let value = String::from_utf8(value).map_err(|_| {
            Error::Input(format!(
                "secret `{name}` is not valid UTF-8; cannot inject or export it as text"
            ))
        })?;
        entries.push((name, value));
    }
    Ok(entries)
}

/// `sotto run` in machine mode: decrypt via SOTTO_TOKEN and inject.
fn machine_run(token: &str, args: Vec<String>) -> Result<()> {
    run_with_entries(machine_entries(token)?, args)
}

/// `sotto export` in machine mode.
fn machine_export(token: &str, format: ExportFormat, reveal: bool) -> Result<()> {
    export_with_entries(machine_entries(token)?, format, reveal)
}

#[cfg(test)]
mod tests {
    use super::env_template;
    use clap::{CommandFactory, Parser};
    use sotto_cli::commands::App;
    use sotto_cli::config::Config;
    use sotto_cli::dotenv;
    use sotto_cli::keychain::MemoryKeychain;
    use sotto_cli::remote::api::{MachineTokenInfo, MemberInfo};
    use sotto_cli::remote::sync::HistoryVersion;
    use sotto_cli::session;
    use sotto_cli::store::{SecretVersion, Store, SyncSecret};
    use sotto_cli::vault::Vault;
    use std::collections::BTreeMap;
    use std::time::Duration;

    use super::{
        display_secret, env_diff_summary, env_list_json, history_json, history_line, import_dotenv,
        local_version, login_config, machine_token_list_json, org_members_json, plan_dotenv_import,
        preview_dotenv_import, render_env_diff_rows, set_confirmation, Cli, CloudCommand, Command,
        EnvCommand, OrgCommand, SharesCommand, ThemeCommand, TokenCommand,
    };
    use super::{exec_or_replace, run_with_entries, Error};

    /// An unlocked in-memory store and keychain holding one project, configured for `dev`.
    fn unlocked_project() -> (Store, MemoryKeychain, Config) {
        project_fixture(Store::open_in_memory().expect("in-memory store"))
    }

    fn project_fixture(store: Store) -> (Store, MemoryKeychain, Config) {
        let keychain = MemoryKeychain::default();
        session::init(&store, &keychain, b"pw", Duration::from_secs(3600))
            .expect("initialise test identity");
        let master = session::current_master_key(&keychain)
            .expect("read session")
            .expect("unlocked session");
        let keypair = session::account_keypair(&store, &master).expect("account keypair");
        let project = Vault::create_project(&store, &keypair, "acme").expect("test project");
        let config = Config {
            project_id: project.id,
            project: "acme".into(),
            environment: "dev".into(),
            org_id: None,
        };
        (store, keychain, config)
    }

    #[test]
    fn check_cli_reports_sorted_missing_names_and_honours_environment_override() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("vault.db");
        let (store, keychain, dev) = project_fixture(Store::open(&db_path).unwrap());
        dev.save_to(dir.path()).unwrap();
        let app = App::new(&store, &keychain);
        let staging = Config {
            environment: "staging".into(),
            ..dev.clone()
        };
        app.set(&dev, "PRESENT", b"stored-value-canary").unwrap();
        app.set(&dev, "EXTRA", b"extra-value-canary").unwrap();
        for name in ["PRESENT", "ALPHA", "ZULU", "EXTRA"] {
            app.set(&staging, name, b"staging-value-canary").unwrap();
        }
        drop(store);
        let before = std::fs::read(&db_path).unwrap();
        let template = "\u{feff}# template\nZULU=template-canary\nexport ALPHA=\nPRESENT=\nZULU='another-canary'\n";
        let template_path = dir.path().join(".env.example");
        std::fs::write(&template_path, template).unwrap();

        let check = |options: &[&str]| {
            let cli = Cli::try_parse_from(
                ["sotto", "check", ".env.example"]
                    .into_iter()
                    .chain(options.iter().copied()),
            )
            .unwrap();
            let Some(Command::Check(args)) = cli.command else {
                panic!("expected check command");
            };
            let mut output = Vec::new();
            let result = args.run(
                dir.path(),
                cli.env.as_deref(),
                &db_path,
                &keychain,
                std::io::empty(),
                &mut output,
            );
            (result, String::from_utf8(output).unwrap())
        };

        let (result, output) = check(&[]);
        let error = result.unwrap_err();
        assert_eq!(error.exit_code(), 1);
        assert_eq!(error.to_string(), "missing required names");
        assert_eq!(output, "ALPHA\nZULU\n");

        let (result, output) = check(&["--json"]);
        assert_eq!(result.unwrap_err().exit_code(), 1);
        assert_eq!(output, "{\"missing\":[\"ALPHA\",\"ZULU\"]}\n");

        let (result, output) = check(&["--env", "staging"]);
        result.unwrap();
        assert_eq!(output, "All required names are present\n");

        let (result, output) = check(&["--json", "--env", "staging"]);
        result.unwrap();
        assert_eq!(output, "{\"missing\":[]}\n");

        assert_eq!(Config::load_from(dir.path()).unwrap(), dev);
        assert_eq!(std::fs::read_to_string(&template_path).unwrap(), template);
        assert_eq!(std::fs::read(&db_path).unwrap(), before);
    }

    #[test]
    fn check_cli_rejects_bad_templates_without_disclosing_contents_or_creating_a_store() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("vault.db");
        let cli = Cli::try_parse_from(["sotto", "check", ".env.example", "--json"]).unwrap();
        let Some(Command::Check(args)) = cli.command else {
            panic!("expected check command");
        };
        let keychain = MemoryKeychain::default();
        let mut output = Vec::new();

        let unreadable = args
            .run(
                dir.path(),
                None,
                &db_path,
                &keychain,
                std::io::empty(),
                &mut output,
            )
            .unwrap_err();
        assert!(matches!(unreadable, Error::Io(_)));

        std::fs::write(
            dir.path().join(".env.example"),
            "sensitive invalid name=template-canary",
        )
        .unwrap();
        let malformed = args
            .run(
                dir.path(),
                None,
                &db_path,
                &keychain,
                std::io::empty(),
                &mut output,
            )
            .unwrap_err();
        assert!(matches!(malformed, Error::Input(_)));
        assert!(malformed
            .to_string()
            .ends_with("is a malformed dotenv template"));
        assert!(!malformed.to_string().contains("sensitive invalid name"));
        assert!(!malformed.to_string().contains("template-canary"));
        assert!(output.is_empty());
        assert!(!db_path.exists());
    }

    #[test]
    fn check_cli_reads_the_template_from_stdin_like_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("vault.db");
        let (store, keychain, dev) = project_fixture(Store::open(&db_path).unwrap());
        dev.save_to(dir.path()).unwrap();
        let app = App::new(&store, &keychain);
        for name in ["PRESENT", "EXTRA"] {
            app.set(&dev, name, b"stored-value-canary").unwrap();
        }
        drop(store);
        let template = "# template\nZULU=template-canary\nexport ALPHA=\nPRESENT=\nZULU=\n";
        std::fs::write(dir.path().join(".env.example"), template).unwrap();

        let check = |args: &[&str], input: &str| {
            let cli =
                Cli::try_parse_from(["sotto", "check"].into_iter().chain(args.iter().copied()))
                    .unwrap();
            let Some(Command::Check(args)) = cli.command else {
                panic!("expected check command");
            };
            let mut output = Vec::new();
            let result = args.run(
                dir.path(),
                cli.env.as_deref(),
                &db_path,
                &keychain,
                input.as_bytes(),
                &mut output,
            );
            (result, String::from_utf8(output).unwrap())
        };

        for json in [false, true] {
            let flag: &[&str] = if json { &["--json"] } else { &[] };
            let from_file = check(&[&[".env.example"], flag].concat(), "");
            let from_stdin = check(&[&["--stdin"], flag].concat(), template);
            assert_eq!(from_file.1, from_stdin.1);
            assert_eq!(from_stdin.0.unwrap_err().exit_code(), 1);
        }
        assert_eq!(check(&["--stdin"], template).1, "ALPHA\nZULU\n");
        let (result, output) = check(&["--stdin", "--json"], "PRESENT=\n");
        result.unwrap();
        assert_eq!(output, "{\"missing\":[]}\n");

        let (result, output) = check(&["--stdin"], "bad name=template-canary");
        let error = result.unwrap_err();
        assert!(matches!(error, Error::Input(_)));
        assert_eq!(
            error.to_string(),
            "standard input is a malformed dotenv template"
        );
        assert!(output.is_empty());
    }

    #[test]
    fn check_cli_requires_exactly_one_template_source() {
        assert!(Cli::try_parse_from(["sotto", "check"]).is_err());
        assert!(Cli::try_parse_from(["sotto", "check", ".env.example", "--stdin"]).is_err());
        assert!(Cli::try_parse_from(["sotto", "check", "--stdin"]).is_ok());
    }

    const IMPORT_UPDATED: &str = "SYNTHETIC_UPDATED";
    const IMPORT_OMITTED: &str = "SYNTHETIC_OMITTED";
    const IMPORT_ADDED: &str = "SYNTHETIC_ADDED";

    /// Seeds the import target `staging` with a secret that already has two versions and one
    /// the import file omits, and `dev` with distinct values under the same names. Returns
    /// `(store, keychain, staging, dev)`.
    fn seeded_import_environments() -> (Store, MemoryKeychain, Config, Config) {
        let (store, keychain, dev) = unlocked_project();
        let staging = Config {
            environment: "staging".into(),
            ..dev.clone()
        };
        {
            let app = App::new(&store, &keychain);
            for (config, name, value) in [
                (&staging, IMPORT_UPDATED, "staging-updated-v1"),
                (&staging, IMPORT_UPDATED, "staging-updated-v2"),
                (&staging, IMPORT_OMITTED, "staging-omitted-v1"),
                (&dev, IMPORT_UPDATED, "dev-updated-v1"),
                (&dev, IMPORT_OMITTED, "dev-omitted-v1"),
            ] {
                app.set(config, name, value.as_bytes())
                    .expect("seed synthetic secret");
            }
        }
        (store, keychain, staging, dev)
    }

    fn named_values(pairs: &[(&str, &str)]) -> Vec<(String, Vec<u8>)> {
        pairs
            .iter()
            .map(|(name, value)| (name.to_string(), value.as_bytes().to_vec()))
            .collect()
    }

    /// The stable store id behind a secret name, so a delete and recreate shows up as a new id.
    fn secret_id(store: &Store, keychain: &MemoryKeychain, config: &Config, name: &str) -> String {
        let master = session::current_master_key(keychain)
            .expect("read session")
            .expect("unlocked session");
        let keypair = session::account_keypair(store, &master).expect("account keypair");
        Vault::open(store, &keypair, &config.project_id, &config.environment)
            .expect("open vault")
            .find_id_by_name(name)
            .expect("resolve secret name")
            .unwrap_or_else(|| panic!("{name} has no stored secret"))
    }

    /// Every stored row of one environment, tombstones included, keyed by secret id with its
    /// retained versions. Equal ciphertext proves a secret was not rewritten.
    type RawEnvironment = BTreeMap<String, (SyncSecret, Vec<SecretVersion>)>;

    fn raw_environment(store: &Store, config: &Config) -> RawEnvironment {
        let env = store
            .get_environment(&config.project_id, &config.environment)
            .expect("read environment")
            .expect("environment exists");
        store
            .all_secrets(&env.id)
            .expect("list stored secrets")
            .into_iter()
            .map(|row| {
                let versions = store.secret_versions(&row.id).expect("list versions");
                (row.id.clone(), (row, versions))
            })
            .collect()
    }

    #[test]
    fn dotenv_import_updates_and_adds_in_target_environment_only() {
        let (store, keychain, staging, dev) = seeded_import_environments();
        let app = App::new(&store, &keychain);
        let updated_id = secret_id(&store, &keychain, &staging, IMPORT_UPDATED);
        let omitted_id = secret_id(&store, &keychain, &staging, IMPORT_OMITTED);
        let staging_before = raw_environment(&store, &staging);
        let dev_before = raw_environment(&store, &dev);
        let dir = tempfile::tempdir().expect("temporary directory");
        let file = dir.path().join("synthetic.env");
        let input =
            format!("{IMPORT_UPDATED}=staging-updated-v3\n{IMPORT_ADDED}=staging-added-v1\n");
        std::fs::write(&file, &input).expect("write fixture");

        import_dotenv(&app, &staging, &file).expect("import succeeds");

        assert!(file.is_file(), "import must leave its input in place");
        assert_eq!(
            std::fs::read(&file).expect("read input back"),
            input.as_bytes()
        );
        assert_eq!(
            app.entries(&staging).expect("staging entries"),
            named_values(&[
                (IMPORT_ADDED, "staging-added-v1"),
                (IMPORT_OMITTED, "staging-omitted-v1"),
                (IMPORT_UPDATED, "staging-updated-v3"),
            ])
        );

        // The other environment keeps its values, rows and history byte for byte.
        assert_eq!(raw_environment(&store, &dev), dev_before);
        assert_eq!(
            app.entries(&dev).expect("dev entries"),
            named_values(&[
                (IMPORT_OMITTED, "dev-omitted-v1"),
                (IMPORT_UPDATED, "dev-updated-v1"),
            ])
        );

        // Existing names keep their secret ids, so nothing was deleted and recreated.
        assert_eq!(
            secret_id(&store, &keychain, &staging, IMPORT_UPDATED),
            updated_id
        );
        assert_eq!(
            secret_id(&store, &keychain, &staging, IMPORT_OMITTED),
            omitted_id
        );
        let added_id = secret_id(&store, &keychain, &staging, IMPORT_ADDED);

        let mut staging_after = raw_environment(&store, &staging);
        let omitted_after = staging_after
            .remove(&omitted_id)
            .expect("omitted secret row is kept");
        assert_eq!(
            omitted_after, staging_before[&omitted_id],
            "omitted secret must not be rewritten"
        );

        let (updated_row, updated_versions) = staging_after
            .remove(&updated_id)
            .expect("updated secret row is kept");
        let (_, versions_before) = &staging_before[&updated_id];
        assert!(!updated_row.deleted);
        assert_eq!(updated_row.version, 3);
        assert_eq!(
            updated_versions.len(),
            versions_before.len() + 1,
            "import must append exactly one version"
        );
        assert_eq!(
            &updated_versions[..versions_before.len()],
            versions_before.as_slice(),
            "earlier versions must be kept as stored"
        );
        let updated_history: Vec<_> = app
            .secret_history(&staging, IMPORT_UPDATED)
            .expect("updated history")
            .into_iter()
            .map(|item| (item.version, item.value))
            .collect();
        assert_eq!(
            updated_history,
            vec![
                (3, Some(b"staging-updated-v3".to_vec())),
                (2, Some(b"staging-updated-v2".to_vec())),
                (1, Some(b"staging-updated-v1".to_vec())),
            ]
        );

        let (added_row, added_versions) = staging_after
            .remove(&added_id)
            .expect("added secret row is stored");
        assert!(!added_row.deleted);
        assert_eq!(added_row.version, 1);
        assert_eq!(added_versions.len(), 1);
        assert!(
            staging_after.is_empty(),
            "unexpected extra rows: {:?}",
            staging_after.keys().collect::<Vec<_>>()
        );
    }

    #[test]
    fn dotenv_import_of_empty_or_comment_only_file_is_a_no_op() {
        let (store, keychain, staging, dev) = seeded_import_environments();
        let app = App::new(&store, &keychain);
        let staging_before = raw_environment(&store, &staging);
        let dev_before = raw_environment(&store, &dev);
        let seeded = named_values(&[
            (IMPORT_OMITTED, "staging-omitted-v1"),
            (IMPORT_UPDATED, "staging-updated-v2"),
        ]);
        let dir = tempfile::tempdir().expect("temporary directory");

        for (label, input) in [
            ("empty", ""),
            (
                "comment-only",
                "# synthetic comment\n\n# SYNTHETIC_UPDATED=commented-out\n",
            ),
        ] {
            let file = dir.path().join(format!("{label}.env"));
            std::fs::write(&file, input).expect("write fixture");

            import_dotenv(&app, &staging, &file).expect("import succeeds");

            assert_eq!(
                app.entries(&staging).expect("staging entries"),
                seeded,
                "{label}"
            );
            assert_eq!(
                raw_environment(&store, &staging),
                staging_before,
                "{label}: target rows or history changed"
            );
            assert_eq!(
                raw_environment(&store, &dev),
                dev_before,
                "{label}: other environment changed"
            );
            assert!(file.is_file(), "{label}: input removed");
            assert_eq!(
                std::fs::read(&file).expect("read input back"),
                input.as_bytes(),
                "{label}"
            );
        }
    }

    #[test]
    fn dotenv_import_parse_error_includes_path_and_writes_nothing() {
        let (store, keychain, config) = unlocked_project();
        let app = App::new(&store, &keychain);
        let dir = tempfile::tempdir().expect("temporary directory");
        let file = dir.path().join("broken dotenv.env");
        std::fs::write(&file, "VALID=kept-out\nnot-an-assignment\n").expect("write fixture");

        let error = import_dotenv(&app, &config, &file).expect_err("import must fail");
        let rendered = error.to_string();
        assert!(rendered.contains(&file.display().to_string()), "{rendered}");
        assert!(
            rendered.contains("invalid .env line 2: expected KEY=value"),
            "{rendered}"
        );
        assert_eq!(error.exit_code(), 1);
        assert!(app.list(&config).expect("list secrets").is_empty());
    }

    fn dry_run_report(
        app: &App,
        config: &Config,
        file: &std::path::Path,
    ) -> (String, Result<(), Error>) {
        let mut out = Vec::new();
        let result = preview_dotenv_import(app, config, file, &mut out);
        (String::from_utf8(out).expect("utf-8 report"), result)
    }

    #[test]
    fn dotenv_import_dry_run_reports_planned_writes_in_file_order_and_writes_nothing() {
        let (store, keychain, staging, dev) = seeded_import_environments();
        let app = App::new(&store, &keychain);
        let staging_before = raw_environment(&store, &staging);
        let dev_before = raw_environment(&store, &dev);
        let dir = tempfile::tempdir().expect("temporary directory");
        let file = dir.path().join("synthetic.env");
        // IMPORT_UPDATED already holds this exact value; an import would still add a version.
        let input = format!(
            "{IMPORT_UPDATED}=staging-updated-v2\n{IMPORT_ADDED}=first-value\n{IMPORT_ADDED}=second-value\n"
        );
        std::fs::write(&file, &input).expect("write fixture");

        let (report, result) = dry_run_report(&app, &staging, &file);

        result.expect("dry run succeeds");
        assert_eq!(
            report,
            format!("staging\nupdate  {IMPORT_UPDATED}\nadd     {IMPORT_ADDED}\nupdate  {IMPORT_ADDED}\n")
        );
        for value in ["staging-updated-v2", "first-value", "second-value"] {
            assert!(
                !report.contains(value),
                "preview must not print values: {report}"
            );
        }
        // Stored rows and every version history are byte for byte unchanged, in both environments.
        assert_eq!(raw_environment(&store, &staging), staging_before);
        assert_eq!(raw_environment(&store, &dev), dev_before);
        assert_eq!(
            std::fs::read(&file).expect("read input back"),
            input.as_bytes()
        );
    }

    #[test]
    fn dotenv_import_dry_run_matches_what_the_real_import_then_does() {
        let (store, keychain, staging, _dev) = seeded_import_environments();
        let app = App::new(&store, &keychain);
        let dir = tempfile::tempdir().expect("temporary directory");
        let file = dir.path().join("synthetic.env");
        std::fs::write(&file, format!("{IMPORT_ADDED}=a\n{IMPORT_UPDATED}=b\n")).expect("write");
        let before: Vec<String> = app.list(&staging).expect("names before");

        let (report, result) = dry_run_report(&app, &staging, &file);
        result.expect("dry run succeeds");
        assert_eq!(app.list(&staging).expect("names after dry run"), before);

        import_dotenv(&app, &staging, &file).expect("import succeeds");
        let after = app.list(&staging).expect("names after import");
        assert!(report.contains(&format!("add     {IMPORT_ADDED}")));
        assert!(
            !before.contains(&IMPORT_ADDED.to_string())
                && after.contains(&IMPORT_ADDED.to_string())
        );
        assert!(report.contains(&format!("update  {IMPORT_UPDATED}")));
        assert!(before.contains(&IMPORT_UPDATED.to_string()));
    }

    #[test]
    fn dotenv_import_dry_run_parse_error_prints_no_partial_preview() {
        let (store, keychain, config) = unlocked_project();
        let app = App::new(&store, &keychain);
        let dir = tempfile::tempdir().expect("temporary directory");
        let file = dir.path().join("broken dotenv.env");
        std::fs::write(&file, "VALID=kept-out\nnot-an-assignment\n").expect("write fixture");

        let (report, result) = dry_run_report(&app, &config, &file);

        let error = result.expect_err("dry run must fail");
        let rendered = error.to_string();
        assert!(rendered.contains(&file.display().to_string()), "{rendered}");
        assert!(
            rendered.contains("invalid .env line 2: expected KEY=value"),
            "{rendered}"
        );
        assert_eq!(error.exit_code(), 1);
        assert!(
            report.is_empty(),
            "no partial preview expected, got: {report}"
        );
        assert!(app.list(&config).expect("list secrets").is_empty());
    }

    #[test]
    fn dotenv_import_plan_treats_repeats_and_existing_names_as_updates() {
        let existing = vec!["A".to_string()];
        let pairs: Vec<(String, String)> = ["A", "B", "B", "C", "A"]
            .iter()
            .map(|name| (name.to_string(), "v".to_string()))
            .collect();
        let plan: Vec<(String, &str)> = plan_dotenv_import(&existing, &pairs)
            .into_iter()
            .map(|(action, name)| (format!("{action:?}"), name))
            .collect();
        assert_eq!(
            plan,
            [
                ("Update", "A"),
                ("Add", "B"),
                ("Update", "B"),
                ("Add", "C"),
                ("Update", "A")
            ]
            .map(|(action, name)| (action.to_string(), name))
        );
        assert!(plan_dotenv_import(&existing, &[]).is_empty());
    }

    #[test]
    fn import_dry_run_flag_is_documented_and_rejected_with_cloud() {
        let parsed = Cli::try_parse_from(["sotto", "import", "--dry-run", ".env"]).expect("parses");
        assert!(matches!(
            parsed.command,
            Some(Command::Import {
                dry_run: true,
                cloud: false,
                ..
            })
        ));
        let conflict =
            match Cli::try_parse_from(["sotto", "import", "--dry-run", "--cloud", "bundle.json"]) {
                Ok(_) => panic!("--dry-run must conflict with --cloud"),
                Err(error) => error,
            };
        assert_eq!(conflict.kind(), clap::error::ErrorKind::ArgumentConflict);

        let mut command = Cli::command();
        let help = command
            .find_subcommand_mut("import")
            .expect("import subcommand should exist")
            .render_long_help()
            .to_string();
        for expected in [
            "--dry-run",
            "sotto import --dry-run --env staging .env.staging",
            "in file order",
            "writes nothing",
            "cannot be combined with --cloud",
        ] {
            assert!(help.contains(expected), "missing {expected:?} in:\n{help}");
        }
    }

    #[test]
    fn run_help_explains_command_forwarding() {
        let mut command = Cli::command();
        let run = command
            .find_subcommand_mut("run")
            .expect("run subcommand should exist");
        let help = run.render_long_help().to_string();

        assert!(help.contains("sotto run -- npm start"));
        assert!(help.contains("sotto run --env staging -- npm test"));
        assert!(help.contains("sotto run -- python -c \"print('hello')\""));
        assert!(help.contains("Sotto options go before --"));
    }

    #[test]
    fn sync_help_explains_scope_and_local_effects() {
        for name in ["push", "pull"] {
            let mut command = Cli::command();
            let help = command
                .find_subcommand_mut(name)
                .expect("sync subcommand should exist")
                .render_long_help()
                .to_string();
            assert!(help.contains(&format!("sotto {name} --env staging")));
            assert!(help.contains("one environment in the current project"));
            assert!(help.contains("--env changes only this invocation"));
            assert!(help.contains("server login"));
            if name == "push" {
                assert!(help.contains("Push first applies a fresh server snapshot locally"));
                assert!(help.contains("unlocked local vault"));
            } else {
                assert!(help.contains("Pull does not require"));
                assert!(help.contains("It does not upload local"));
            }
            let cli = Cli::try_parse_from(["sotto", name, "--env", "staging"]).unwrap();
            assert_eq!(cli.env.as_deref(), Some("staging"));
        }
    }

    #[test]
    fn set_help_explains_prompt_and_stdin_input() {
        let mut command = Cli::command();
        let help = command
            .find_subcommand_mut("set")
            .expect("set subcommand should exist")
            .render_long_help()
            .to_string();

        for expected in [
            "sotto set DATABASE_URL",
            "sotto set PRIVATE_KEY --stdin < ./example-key.txt",
            "printf '%s' 'example-value' | sotto set EXAMPLE --stdin",
            "reads until EOF",
            "trailing newlines",
            "does not trim or interpolate",
            "not a dotenv import",
            "--value and --stdin cannot be combined",
            "shell history and process arguments",
            "unlock the local identity first",
            "synthetic value",
        ] {
            assert!(help.contains(expected), "missing {expected:?} in:\n{help}");
        }
    }

    #[test]
    fn env_use_help_explains_persistence_and_picker() {
        let mut command = Cli::command();
        let help = command
            .find_subcommand_mut("env")
            .unwrap()
            .find_subcommand_mut("use")
            .unwrap()
            .render_long_help()
            .to_string();

        for expected in [
            "sotto env ls",
            "sotto env use staging",
            "sotto env use",
            "nearest discovered sotto.toml",
            "project subdirectory",
            "existing local environments",
            "does not create an environment",
            "sotto ls --env staging",
            "does not save a new default",
            "stdin, stdout and stderr",
            "CI",
            "TERM=dumb",
            "explicit name",
            "Esc or Ctrl-C",
            "without changing the saved environment",
            "does not copy secrets or push/pull data",
        ] {
            assert!(help.contains(expected), "missing {expected:?} in:\n{help}");
        }
    }

    #[test]
    fn task_approvals_json_flag_and_filter_parse() {
        assert!(Cli::try_parse_from(["sotto", "task", "approvals", "--json"]).is_ok());
        let cli = Cli::try_parse_from(["sotto", "task", "approvals", "--json", "--env", "staging"])
            .unwrap();
        assert_eq!(cli.env.as_deref(), Some("staging"));
    }

    #[test]
    fn task_approvals_help_explains_json_and_stored_records() {
        let mut command = Cli::command();
        let help = command
            .find_subcommand_mut("task")
            .unwrap()
            .find_subcommand_mut("approvals")
            .unwrap()
            .render_long_help()
            .to_string();
        for expected in [
            "--json",
            "sotto task approvals --json",
            "sotto task approvals --json --env staging",
            "stored approval records",
            "not a guarantee that a task can currently run",
            "all stored environments",
        ] {
            assert!(help.contains(expected), "missing {expected:?} in:\n{help}");
        }
    }

    #[test]
    fn import_help_explains_literal_and_quoted_values() {
        let mut command = Cli::command();
        let help = command
            .find_subcommand_mut("import")
            .expect("import subcommand should exist")
            .render_long_help()
            .to_string();

        for expected in [
            "sotto import .env",
            "$OTHER",
            "${OTHER}",
            "inline # is part of the value",
            "Single-quoted values are literal",
            "Physical multiline values are unsupported",
            "Double-quoted values decode",
        ] {
            assert!(help.contains(expected), "missing {expected:?} in:\n{help}");
        }
    }

    #[test]
    fn export_help_distinguishes_plaintext_and_cloud_bundles() {
        let mut command = Cli::command();
        let help = command
            .find_subcommand_mut("export")
            .expect("export subcommand should exist")
            .render_long_help()
            .to_string();

        for expected in [
            "sotto export --format dotenv > .env",
            "sotto export --cloud ./example-export.json",
            "prints plaintext values from the active environment",
            "encrypted account export from the configured server",
            "requires login and server export eligibility",
            "does not require the local vault to be unlocked",
        ] {
            assert!(help.contains(expected), "missing {expected:?} in:\n{help}");
        }
    }

    #[test]
    fn import_help_explains_cloud_restore_requirements() {
        let mut command = Cli::command();
        let help = command
            .find_subcommand_mut("import")
            .expect("import subcommand should exist")
            .render_long_help()
            .to_string();

        for expected in [
            "sotto import --cloud ./example-export.json",
            "local encrypted bundle without server login",
            "original Secret Key and master password",
            "The bundle does not replace either",
            "refuses a local store that already has an identity",
            "Ordinary dotenv import does not accept it",
        ] {
            assert!(help.contains(expected), "missing {expected:?} in:\n{help}");
        }
    }

    #[test]
    fn history_and_rollback_help_explain_versions() {
        let mut command = Cli::command();
        let history = command
            .find_subcommand_mut("history")
            .expect("history subcommand should exist")
            .render_long_help()
            .to_string();
        assert!(history.contains("sotto history DATABASE_URL --reveal"));
        assert!(history.contains("sotto history DATABASE_URL --json"));
        assert!(history.contains("size_bytes"));
        assert!(history.contains("--reveal prints plaintext values"));

        let rollback = command
            .find_subcommand_mut("rollback")
            .expect("rollback subcommand should exist")
            .render_long_help()
            .to_string();
        assert!(rollback.contains("sotto rollback DATABASE_URL 2"));
        assert!(rollback.contains("without erasing history"));
        assert!(rollback.contains("1 or greater"), "{rollback}");
    }

    #[test]
    fn history_parser_accepts_json_and_rejects_reveal_conflict() {
        let cli = Cli::try_parse_from(["sotto", "history", "DATABASE_URL", "--json"])
            .expect("history JSON should parse");
        assert!(matches!(
            cli.command,
            Some(Command::History {
                json: true,
                reveal: false,
                ..
            })
        ));

        let error =
            match Cli::try_parse_from(["sotto", "history", "DATABASE_URL", "--json", "--reveal"]) {
                Ok(_) => panic!("history JSON and reveal should conflict"),
                Err(error) => error,
            };
        assert!(error.to_string().contains("cannot be used with"));
    }

    #[test]
    fn history_json_contains_metadata_only_for_all_rows() {
        let mut versions = vec![
            HistoryVersion {
                version: 3,
                value: Some(b"readable".to_vec()),
            },
            HistoryVersion {
                version: 2,
                value: Some(vec![0xff, 0x00]),
            },
            HistoryVersion {
                version: 1,
                value: Some(Vec::new()),
            },
            HistoryVersion {
                version: 0,
                value: None,
            },
        ];

        let output = history_json(&mut versions).expect("history JSON should serialize");
        let rows: serde_json::Value =
            serde_json::from_str(&output).expect("history JSON should parse");
        assert_eq!(
            rows,
            serde_json::json!([
                {"version": 3, "readable": true, "size_bytes": 8},
                {"version": 2, "readable": true, "size_bytes": 2},
                {"version": 1, "readable": true, "size_bytes": 0},
                {"version": 0, "readable": false, "size_bytes": null},
            ])
        );
        assert!(rows
            .as_array()
            .expect("history rows should be an array")
            .iter()
            .all(|row| row.get("value").is_none()));
        assert_eq!(versions[0].value, Some(Vec::new()));
        assert_eq!(versions[1].value, Some(Vec::new()));
    }

    #[test]
    fn get_at_version_parser_accepts_positive_versions_and_rejects_non_positive() {
        for version in [1_i64, 7, i64::MAX] {
            let value = version.to_string();
            let cli = Cli::try_parse_from(["sotto", "get", "DATABASE_URL", "--at-version", &value])
                .unwrap_or_else(|err| panic!("version {version} should parse: {err}"));
            assert!(matches!(
                cli.command,
                Some(Command::Get {
                    at_version: Some(parsed),
                    ..
                }) if parsed == version
            ));
        }
        for args in [
            vec!["sotto", "get", "DATABASE_URL", "--at-version", "0"],
            vec!["sotto", "get", "DATABASE_URL", "--at-version", "-1"],
        ] {
            assert!(
                Cli::try_parse_from(&args).is_err(),
                "non-positive version should fail: {args:?}"
            );
        }
    }

    #[test]
    fn local_version_reads_exact_bytes_without_changing_the_current_value() {
        let (store, keychain, config) = unlocked_project();
        let app = App::new(&store, &keychain);
        app.set(&config, "BUILD_CERT", &[0xff, 0x00, 0x0a])
            .expect("v1");
        app.set(&config, "BUILD_CERT", b"").expect("v2");
        app.set(&config, "BUILD_CERT", b"current\n").expect("v3");

        let before: Vec<_> = app
            .secret_history(&config, "BUILD_CERT")
            .expect("history before")
            .into_iter()
            .map(|item| (item.version, item.value))
            .collect();
        assert_eq!(
            local_version(&app, &config, "BUILD_CERT", 1).expect("v1 bytes"),
            vec![0xff, 0x00, 0x0a],
            "binary and trailing bytes must round-trip"
        );
        assert_eq!(
            local_version(&app, &config, "BUILD_CERT", 2).expect("v2 empty"),
            Vec::<u8>::new(),
            "an empty version must stay empty"
        );
        assert_eq!(
            app.get(&config, "BUILD_CERT").expect("current value"),
            b"current\n",
            "reading an old version must not change the active value"
        );
        let after: Vec<_> = app
            .secret_history(&config, "BUILD_CERT")
            .expect("history after")
            .into_iter()
            .map(|item| (item.version, item.value))
            .collect();
        assert_eq!(after, before, "history must not change");
        assert!(
            matches!(
                local_version(&app, &config, "BUILD_CERT", 99),
                Err(Error::NotFound(_))
            ),
            "a missing version must fail with NotFound"
        );
    }

    #[test]
    fn rollback_parser_accepts_positive_versions_and_rejects_non_positive() {
        for version in [1_i64, 42, i64::MAX] {
            let value = version.to_string();
            let cli = Cli::try_parse_from(["sotto", "rollback", "DATABASE_URL", &value])
                .unwrap_or_else(|err| panic!("version {version} should parse: {err}"));
            assert!(matches!(
                cli.command,
                Some(Command::Rollback {
                    version: parsed,
                    ..
                }) if parsed == version
            ));
        }

        for args in [
            vec!["sotto", "rollback", "DATABASE_URL", "0"],
            vec!["sotto", "rollback", "DATABASE_URL", "--", "-1"],
        ] {
            let err = match Cli::try_parse_from(&args) {
                Ok(_) => panic!("non-positive version should fail: {args:?}"),
                Err(err) => err,
            };
            let rendered = err.to_string();
            assert!(
                rendered.contains("<VERSION>"),
                "diagnostic should name the version argument: {rendered}"
            );
            assert!(
                rendered.contains("1..9223372036854775807"),
                "diagnostic should state the positive range: {rendered}"
            );
        }
    }

    #[test]
    fn run_parser_preserves_forwarded_arguments() {
        let cli = Cli::try_parse_from(["sotto", "run", "--", "npm", "start"])
            .expect("npm example should parse");
        assert!(cli.env.is_none());
        let Some(Command::Run { args }) = cli.command else {
            panic!("expected run command");
        };
        assert_eq!(args, vec!["npm".to_owned(), "start".to_owned()]);

        let cli = Cli::try_parse_from(["sotto", "run", "--env", "staging", "--", "npm", "test"])
            .expect("environment example should parse");
        assert_eq!(cli.env.as_deref(), Some("staging"));
        let Some(Command::Run { args }) = cli.command else {
            panic!("expected run command");
        };
        assert_eq!(args, vec!["npm".to_owned(), "test".to_owned()]);

        let cli = Cli::try_parse_from(["sotto", "run", "--", "python", "-c", "print('hello')"])
            .expect("python example should parse");
        let Some(Command::Run { args }) = cli.command else {
            panic!("expected run command");
        };
        assert_eq!(
            args,
            vec![
                "python".to_owned(),
                "-c".to_owned(),
                "print('hello')".to_owned(),
            ]
        );
    }

    #[test]
    fn run_parser_rejects_missing_command() {
        for args in [
            vec!["sotto", "run"],
            vec!["sotto", "run", "--"],
            vec!["sotto", "run", "--env", "staging", "--"],
        ] {
            let error = match Cli::try_parse_from(&args) {
                Ok(_) => panic!("{args:?} should require a forwarded command"),
                Err(error) => error,
            };

            assert_eq!(
                error.kind(),
                clap::error::ErrorKind::MissingRequiredArgument
            );
            assert!(error.to_string().contains("Usage:"));
        }
    }

    #[test]
    fn theme_and_plain_flags_parse_globally() {
        let cli = Cli::try_parse_from(["sotto", "--theme", "sordino", "status"])
            .expect("--theme should parse");
        assert_eq!(cli.theme.as_deref(), Some("sordino"));
        assert!(!cli.plain);

        let cli =
            Cli::try_parse_from(["sotto", "--plain", "status"]).expect("--plain should parse");
        assert!(cli.plain);
        assert!(cli.theme.is_none());
    }

    #[test]
    fn theme_subcommands_parse() {
        let cli = Cli::try_parse_from(["sotto", "theme", "ls"]).expect("theme ls should parse");
        assert!(matches!(
            cli.command,
            Some(Command::Theme {
                command: Some(ThemeCommand::Ls)
            })
        ));

        let cli = Cli::try_parse_from(["sotto", "theme", "set", "sordino"])
            .expect("theme set should parse");
        let Some(Command::Theme { command }) = cli.command else {
            panic!("expected theme command");
        };
        assert!(matches!(command, Some(ThemeCommand::Set { name }) if name == "sordino"));

        let cli =
            Cli::try_parse_from(["sotto", "theme", "current"]).expect("theme current should parse");
        assert!(matches!(
            cli.command,
            Some(Command::Theme {
                command: Some(ThemeCommand::Current)
            })
        ));

        // Bare `sotto theme` defaults to listing.
        let cli = Cli::try_parse_from(["sotto", "theme"]).expect("bare theme should parse");
        assert!(matches!(
            cli.command,
            Some(Command::Theme { command: None })
        ));
    }

    #[test]
    fn set_confirmation_uses_the_new_theme_palette() {
        use sotto_cli::theme::Theme;
        let message = set_confirmation(&Theme::sordino(), true);
        // Sordino's accent (#c7b47e) previews the just-set theme; nord's (#88c0d0) is the
        // stale palette the confirmation used to borrow from the previously resolved theme.
        assert!(message.contains("\x1b[38;2;199;180;126m"), "{message:?}");
        assert!(!message.contains("\x1b[38;2;136;192;208m"), "{message:?}");

        let plain = set_confirmation(&Theme::sordino(), false);
        assert_eq!(plain, "theme set to sordino");
    }

    #[test]
    fn login_config_keeps_the_saved_theme() {
        use sotto_cli::remote::config::GlobalConfig;
        let existing = GlobalConfig {
            server_url: Some("https://old.example".into()),
            web_url: Some("https://app.example".into()),
            theme: Some("sordino".into()),
            last_user_id: Some("user-old".into()),
        };
        let merged = login_config(
            Some(&existing),
            "https://new.example".into(),
            None,
            "user-1",
        );
        assert_eq!(merged.server_url.as_deref(), Some("https://new.example"));
        assert_eq!(merged.web_url.as_deref(), Some("https://app.example"));
        assert_eq!(merged.theme.as_deref(), Some("sordino"));
        assert_eq!(merged.last_user_id.as_deref(), Some("user-1"));

        // A --web override wins and still keeps the theme; a fresh login starts clean.
        let merged = login_config(
            Some(&existing),
            "https://new.example".into(),
            Some("https://w.example/"),
            "user-1",
        );
        assert_eq!(merged.web_url.as_deref(), Some("https://w.example"));
        assert_eq!(merged.theme.as_deref(), Some("sordino"));
        assert_eq!(merged.last_user_id.as_deref(), Some("user-1"));

        let fresh = login_config(None, "https://new.example".into(), None, "user-1");
        assert_eq!(fresh.theme, None);
        assert_eq!(fresh.web_url, None);
        assert_eq!(fresh.last_user_id.as_deref(), Some("user-1"));
    }

    #[test]
    fn get_help_explains_interactive_selection_and_copying() {
        use clap::CommandFactory;

        let mut command = Cli::command();
        let get = command
            .find_subcommand_mut("get")
            .expect("get subcommand should exist");
        let help = get.render_long_help().to_string();

        for expected in [
            "Omitting NAME opens a picker",
            "--at-version",
            "at-version 1 | openssl dgst -sha256",
            "Scripts must supply NAME",
            "copied to the clipboard automatically unless --no-copy is used",
            "--no-copy does not allow plaintext terminal output",
            "Supplying NAME alone does not copy",
            "sotto get DATABASE_URL --copy",
            "sotto get DATABASE_URL --reveal",
        ] {
            assert!(help.contains(expected), "missing get help text: {expected}");
        }
    }

    #[test]
    fn rm_help_explains_selection_and_confirmation() {
        use clap::CommandFactory;

        let mut command = Cli::command();
        let rm = command
            .find_subcommand_mut("rm")
            .expect("rm subcommand should exist");
        let help = rm.render_long_help().to_string();

        for expected in [
            "Omitting NAME opens a picker",
            "Scripts must supply NAME",
            "with No as the default",
            "--yes (-y) skips only that confirmation",
            "a named removal goes ahead without asking, with or without --yes",
            "sotto push sends the removal",
            "push then keeps that version and the secret stays",
            "does not revoke the credential at its provider",
            "sotto rm DEMO_OBSOLETE_KEY",
            "sotto rm DEMO_OBSOLETE_KEY --env staging --yes",
            "sotto push --env staging",
        ] {
            assert!(help.contains(expected), "missing rm help text: {expected}");
        }
    }

    #[test]
    fn copy_flags_parse_for_get_and_share() {
        let cli = Cli::try_parse_from(["sotto", "get", "KEY", "-c"]).unwrap();
        assert!(matches!(
            cli.command,
            Some(Command::Get {
                copy: true,
                reveal: false,
                ..
            })
        ));

        let cli = Cli::try_parse_from(["sotto", "share", "KEY", "--copy"]).unwrap();
        assert!(matches!(
            cli.command,
            Some(Command::Share {
                copy: true,
                no_copy: false,
                ..
            })
        ));
        let cli = Cli::try_parse_from(["sotto", "share", "KEY", "--no-copy"]).unwrap();
        assert!(matches!(
            cli.command,
            Some(Command::Share {
                copy: false,
                no_copy: true,
                ..
            })
        ));
    }

    #[test]
    fn share_limits_parse_and_reject_invalid_values_before_setup() {
        for views in [1, sotto_cli::remote::share::MAX_VIEWS] {
            let value = views.to_string();
            let cli = Cli::try_parse_from(["sotto", "share", "KEY", "--views", &value]).unwrap();
            assert!(
                matches!(cli.command, Some(Command::Share { views: Some(parsed), .. }) if parsed == views)
            );
        }
        for expire in [1, sotto_cli::remote::share::MAX_TTL_SECONDS] {
            let value = expire.to_string();
            let cli = Cli::try_parse_from(["sotto", "share", "KEY", "--expire", &value]).unwrap();
            assert!(
                matches!(cli.command, Some(Command::Share { expire: Some(parsed), .. }) if parsed == expire)
            );
        }

        for args in [
            vec!["sotto", "share", "KEY", "--views", "0"],
            vec!["sotto", "share", "KEY", "--views", "101"],
            vec!["sotto", "share", "KEY", "--views=-1"],
            vec!["sotto", "share", "KEY", "--expire", "0"],
            vec!["sotto", "share", "KEY", "--expire", "2592001"],
            vec!["sotto", "share", "KEY", "--expire=-1"],
        ] {
            assert!(Cli::try_parse_from(args).is_err());
        }

        let cli = Cli::try_parse_from(["sotto", "share", "KEY"]).unwrap();
        assert!(matches!(
            cli.command,
            Some(Command::Share {
                views: None,
                expire: None,
                ..
            })
        ));
    }

    #[test]
    fn token_lifetime_parses_bounds_and_rejects_out_of_range_values_before_setup() {
        let max = sotto_cli::remote::machine::MAX_LIFETIME_DAYS;
        for days in [1, max] {
            let value = days.to_string();
            let cli =
                Cli::try_parse_from(["sotto", "token", "create", "--expires-in-days", &value])
                    .unwrap();
            assert!(matches!(
                cli.command,
                Some(Command::Token {
                    command: TokenCommand::Create {
                        expires_in_days: Some(parsed),
                        ..
                    }
                }) if parsed == days
            ));
        }

        for value in ["0", "366", "4294967295", "-1"] {
            let flag = format!("--expires-in-days={value}");
            let err = match Cli::try_parse_from(["sotto", "token", "create", &flag]) {
                Ok(_) => panic!("accepted {flag}"),
                Err(err) => err,
            };
            let message = err.to_string();
            assert!(message.contains("--expires-in-days"), "{flag}: {message}");
            assert!(message.contains("1..=365"), "{flag}: {message}");
        }

        // Omitting the flag defers to the server's default lifetime.
        let cli = Cli::try_parse_from(["sotto", "token", "create"]).unwrap();
        assert!(matches!(
            cli.command,
            Some(Command::Token {
                command: TokenCommand::Create {
                    expires_in_days: None,
                    ..
                }
            })
        ));
    }

    #[test]
    fn share_help_explains_interactive_selection_and_supported_limits() {
        let mut command = Cli::command();
        let help = command
            .find_subcommand_mut("share")
            .expect("share subcommand should exist")
            .render_long_help()
            .to_string();

        for expected in [
            "Omitting NAME opens a secret picker",
            "each omitted limit opens its own menu",
            "1-100",
            "1-2592000",
            "Supplying NAME skips only the secret picker",
            "--views and --expire each skip their corresponding limit menu",
            "Press Esc or Ctrl-C",
            "Scripts must supply NAME",
            "one view and no expiry",
            "--no-copy controls clipboard behaviour only",
            "Unlock and --passphrase prompts may still apply",
            "sotto share DATABASE_URL --views 3 --expire 3600",
        ] {
            assert!(
                help.contains(expected),
                "missing share help text: {expected}"
            );
        }
    }

    #[test]
    fn display_secret_keeps_plain_text() {
        assert_eq!(display_secret(b"postgres://prod"), "postgres://prod");
    }

    #[test]
    fn history_line_escapes_revealed_control_and_ansi_bytes() {
        // A newline inside a secret must not split the listing into a second, forged line.
        assert_eq!(
            history_line(3, Some(b"line1\nline2"), true),
            "v3  line1\\nline2"
        );
        // An ESC must not reach the terminal, so it cannot start a real ANSI sequence.
        let rendered = history_line(4, Some(b"\x1b[31mred\x1b[0m"), true);
        assert!(
            !rendered.contains('\x1b'),
            "escape byte must not survive: {rendered}"
        );
        assert!(rendered.contains("\\u{1b}"));
        assert!(rendered.starts_with("v4  "));
    }

    #[test]
    fn history_line_base64_encodes_revealed_non_utf8() {
        let rendered = history_line(2, Some(&[0xff, 0xfe, 0x00]), true);
        assert!(rendered.starts_with("v2  base64:"));
        assert!(
            !rendered.contains('\u{fffd}'),
            "lossy decoding must not be used: {rendered}"
        );
    }

    #[test]
    fn history_line_hides_value_without_reveal() {
        let rendered = history_line(7, Some(b"sup3r-s3cret"), false);
        assert_eq!(rendered, "v7  (12 bytes)");
        assert!(!rendered.contains("sup3r"));
    }

    #[test]
    fn history_line_reports_unreadable_version() {
        assert_eq!(
            history_line(1, None, true),
            "v1  (unreadable - run `sotto pull` first)"
        );
    }

    #[test]
    fn display_secret_escapes_control_and_ansi_sequences() {
        // A newline can't split the diff line, and an ESC can't start a real ANSI sequence.
        assert_eq!(display_secret(b"a\nb"), "a\\nb");
        let rendered = display_secret(b"\x1b[31mred\x1b[0m");
        assert!(
            !rendered.contains('\x1b'),
            "escape byte must not survive: {rendered}"
        );
        assert!(rendered.contains("\\u{1b}"));
    }

    #[test]
    fn display_secret_base64_encodes_non_utf8() {
        // Two distinct non-UTF-8 byte strings must render differently (no lossy collapsing).
        let a = display_secret(&[0xff, 0x00]);
        let b = display_secret(&[0xfe, 0x00]);
        assert!(a.starts_with("base64:"));
        assert_ne!(a, b);
    }

    #[test]
    fn env_diff_parser_and_help_include_differences_only() {
        let cli = Cli::try_parse_from([
            "sotto",
            "env",
            "diff",
            "dev",
            "staging",
            "--differences-only",
        ])
        .expect("sotto env diff --differences-only should parse");
        let Some(Command::Env {
            command:
                EnvCommand::Diff {
                    differences_only,
                    reveal,
                    ..
                },
        }) = cli.command
        else {
            panic!("expected EnvCommand::Diff");
        };
        assert!(differences_only);
        assert!(!reveal);

        let mut command = Cli::command();
        let help = command
            .find_subcommand_mut("env")
            .expect("env subcommand should exist")
            .find_subcommand_mut("diff")
            .expect("env diff subcommand should exist")
            .render_long_help()
            .to_string();
        assert!(help.contains("sotto env diff dev staging --differences-only"));
        assert!(help.contains("hides keys whose values match"));
    }

    #[test]
    fn env_diff_summary_only_parses_and_appears_in_help() {
        let args = ["sotto", "env", "diff", "dev", "staging"];
        let cli = Cli::try_parse_from(args.into_iter().chain(["--summary-only"]))
            .expect("sotto env diff --summary-only should parse");
        assert!(matches!(
            cli.command,
            Some(Command::Env {
                command: EnvCommand::Diff {
                    summary_only: true,
                    differences_only: false,
                    reveal: false,
                    ..
                }
            })
        ));

        let help = Cli::try_parse_from(args.into_iter().chain(["--help"]))
            .err()
            .expect("help should be displayed");
        assert_eq!(help.kind(), clap::error::ErrorKind::DisplayHelp);
        assert!(help
            .to_string()
            .contains("sotto env diff dev staging --summary-only"));
    }

    #[test]
    fn env_diff_summary_only_conflicts_with_row_options() {
        for flag in ["--reveal", "--differences-only"] {
            for flags in [["--summary-only", flag], [flag, "--summary-only"]] {
                let error = Cli::try_parse_from(
                    ["sotto", "env", "diff", "dev", "staging"]
                        .into_iter()
                        .chain(flags),
                )
                .err()
                .expect("conflicting flags should fail to parse");
                assert_eq!(error.kind(), clap::error::ErrorKind::ArgumentConflict);
            }
        }
    }

    #[test]
    fn env_diff_summary_only_counts_each_status_and_includes_zeroes() {
        use super::render_env_diff_counts;
        use sotto_cli::commands::DiffStatus::{Differs, Equal, OnlyLeft, OnlyRight};

        assert_eq!(
            render_env_diff_counts(
                [Equal, OnlyLeft, Differs, OnlyRight, OnlyLeft],
                "dev",
                "staging"
            ),
            "Equal: 1\nDifferent: 1\nOnly in dev: 2\nOnly in staging: 1"
        );
        assert_eq!(
            render_env_diff_counts([], "preview", "production"),
            "Equal: 0\nDifferent: 0\nOnly in preview: 0\nOnly in production: 0"
        );
    }

    #[test]
    fn env_diff_rows_hide_equal_entries_without_changing_counts() {
        use sotto_cli::commands::{DiffEntry, DiffStatus};

        let diff = vec![
            DiffEntry {
                name: "CHANGED".into(),
                status: DiffStatus::Differs,
                left: Some(b"dev-value".to_vec()),
                right: Some(b"stg-value".to_vec()),
            },
            DiffEntry {
                name: "DEV_ONLY".into(),
                status: DiffStatus::OnlyLeft,
                left: Some(b"dev-only".to_vec()),
                right: None,
            },
            DiffEntry {
                name: "SHARED".into(),
                status: DiffStatus::Equal,
                left: Some(b"same".to_vec()),
                right: Some(b"same".to_vec()),
            },
            DiffEntry {
                name: "STG_ONLY".into(),
                status: DiffStatus::OnlyRight,
                left: None,
                right: Some(b"stg-only".to_vec()),
            },
        ];

        let (all_rows, all_differing) = render_env_diff_rows(&diff, "dev", "staging", false, false);
        assert_eq!(all_rows.len(), 4);
        assert_eq!(all_differing, 3);

        let (filtered_rows, filtered_differing) =
            render_env_diff_rows(&diff, "dev", "staging", false, true);
        assert_eq!(
            filtered_rows,
            vec![
                "! CHANGED  (differs)",
                "< DEV_ONLY  (only in dev)",
                "> STG_ONLY  (only in staging)",
            ]
        );
        assert_eq!(filtered_differing, 3);
        assert_eq!(
            env_diff_summary(diff.len(), filtered_differing, "dev", "staging"),
            "4 key(s), 3 difference(s) between dev and staging"
        );

        let (revealed_rows, _) = render_env_diff_rows(&diff, "dev", "staging", true, true);
        assert_eq!(revealed_rows[0], "! CHANGED  dev-value -> stg-value");
    }

    #[test]
    fn env_diff_rows_can_hide_every_matching_entry() {
        use sotto_cli::commands::{DiffEntry, DiffStatus};

        let matching = [DiffEntry {
            name: "SHARED".into(),
            status: DiffStatus::Equal,
            left: Some(b"same".to_vec()),
            right: Some(b"same".to_vec()),
        }];

        let (rows, differing) = render_env_diff_rows(&matching, "dev", "staging", false, true);
        assert!(rows.is_empty());
        assert_eq!(differing, 0);
        assert_eq!(
            env_diff_summary(matching.len(), differing, "dev", "staging"),
            "1 key(s), 0 difference(s) between dev and staging"
        );
    }

    #[test]
    fn env_ls_json_parser_parses_flag() {
        let cli = Cli::try_parse_from(["sotto", "env", "ls", "--json"])
            .expect("sotto env ls --json should parse");
        let Some(Command::Env {
            command: EnvCommand::Ls { json },
        }) = cli.command
        else {
            panic!("expected EnvCommand::Ls");
        };
        assert!(json);

        let cli = Cli::try_parse_from(["sotto", "env", "ls"]).expect("sotto env ls should parse");
        let Some(Command::Env {
            command: EnvCommand::Ls { json },
        }) = cli.command
        else {
            panic!("expected EnvCommand::Ls");
        };
        assert!(!json);
    }

    #[test]
    fn env_template_prints_blank_sorted_assignments() {
        let names = vec!["PAYMENTS_URL".to_string(), "CA_CERT".to_string()];
        let rendered = env_template(&names, None).expect("template should render");
        assert_eq!(rendered, "CA_CERT=\nPAYMENTS_URL=\n");
        let parsed = dotenv::parse(&rendered).expect("template should parse as dotenv");
        assert_eq!(parsed.len(), 2);
        assert!(parsed.iter().all(|(_, value)| value.is_empty()));
    }

    #[test]
    fn env_template_of_an_empty_environment_is_empty() {
        assert_eq!(
            env_template(&[], None).expect("empty template should render"),
            ""
        );
    }

    #[test]
    fn env_template_rejects_a_name_dotenv_cannot_represent() {
        for bad in ["BAD NAME", "1LEADING", "WITH-EQUALS", " SPACED", "SPACED "] {
            let names = vec!["GOOD_KEY".to_string(), bad.to_string()];
            let error = env_template(&names, None).expect_err("invalid name should be refused");
            let message = error.to_string();
            assert!(
                message.contains(bad),
                "error should name the offending key: {message}"
            );
        }
    }

    #[test]
    fn env_template_parses_with_a_global_env_override() {
        let cli = Cli::try_parse_from(["sotto", "--env", "staging", "env", "template"])
            .expect("sotto --env staging env template should parse");
        assert_eq!(cli.env.as_deref(), Some("staging"));
        let Some(Command::Env {
            command: EnvCommand::Template { prefix },
        }) = cli.command
        else {
            panic!("expected EnvCommand::Template");
        };
        assert_eq!(prefix, None);
    }

    #[test]
    fn env_template_filters_literal_prefix_before_validation() {
        let names = ["WEB_Z", "BAD NAME", "XWEB_A", "web_a", "WEB_A"].map(String::from);
        assert_eq!(
            env_template(&names, Some("WEB_")).unwrap(),
            "WEB_A=\nWEB_Z=\n"
        );
        assert_eq!(env_template(&names, Some("WEB*")).unwrap(), "");
    }

    #[test]
    fn env_template_rejects_matching_invalid_names() {
        let names = ["WEB_A", "WEB_Z INVALID"].map(String::from);
        assert!(env_template(&names, Some("WEB_"))
            .unwrap_err()
            .to_string()
            .contains("WEB_Z INVALID"));
    }

    #[test]
    fn env_template_parses_prefix_and_rejects_empty_prefix() {
        let cli = Cli::try_parse_from([
            "sotto", "env", "template", "--env", "staging", "--prefix", "WEB_",
        ])
        .unwrap();
        assert_eq!(cli.env.as_deref(), Some("staging"));
        let Some(Command::Env {
            command: EnvCommand::Template { prefix },
        }) = cli.command
        else {
            panic!("expected EnvCommand::Template");
        };
        assert_eq!(prefix.as_deref(), Some("WEB_"));
        assert!(Cli::try_parse_from(["sotto", "env", "template", "--prefix", ""]).is_err());
        assert!(Cli::try_parse_from(["sotto", "env", "template", "--prefix="]).is_err());
    }

    #[test]
    fn env_locate_parses_and_renders_aligned_statuses() {
        let cli = Cli::try_parse_from(["sotto", "env", "locate", "PAYMENTS_URL"]).unwrap();
        let Some(Command::Env {
            command: EnvCommand::Locate { name },
        }) = cli.command
        else {
            panic!("expected EnvCommand::Locate");
        };
        assert_eq!(name, "PAYMENTS_URL");
        assert!(Cli::try_parse_from(["sotto", "env", "locate"]).is_err());
        let Err(help) = Cli::try_parse_from(["sotto", "env", "locate", "--help"]) else {
            panic!("expected locate help");
        };
        assert!(help.to_string().contains("sotto env locate PAYMENTS_URL"));

        let rows = [
            ("dev".into(), true),
            ("prod".into(), false),
            ("staging".into(), true),
        ];
        assert_eq!(
            super::render_env_locations(&rows),
            "dev      present\nprod     missing\nstaging  present\n"
        );
        assert!(super::render_env_locations(&[]).is_empty());
    }

    #[test]
    fn token_ls_json_parser_parses_flag() {
        let cli = Cli::try_parse_from(["sotto", "token", "ls", "--json"])
            .expect("sotto token ls --json should parse");
        let Some(Command::Token {
            command: TokenCommand::Ls { json },
        }) = cli.command
        else {
            panic!("expected TokenCommand::Ls");
        };
        assert!(json);
    }

    #[test]
    fn org_members_json_parser_parses_flag() {
        let cli = Cli::try_parse_from(["sotto", "org", "members", "org-1", "--json"])
            .expect("sotto org members --json should parse");
        let Some(Command::Org {
            command: OrgCommand::Members { org_id, json },
        }) = cli.command
        else {
            panic!("expected OrgCommand::Members");
        };
        assert_eq!(org_id, "org-1");
        assert!(json);

        let cli = Cli::try_parse_from(["sotto", "org", "members", "org-1"])
            .expect("sotto org members should parse");
        let Some(Command::Org {
            command: OrgCommand::Members { org_id, json },
        }) = cli.command
        else {
            panic!("expected OrgCommand::Members");
        };
        assert_eq!(org_id, "org-1");
        assert!(!json);
    }

    #[test]
    fn org_audit_limit_parses_positive_values_and_rejects_non_positive_values() {
        for value in [1, 500, 501] {
            let text = value.to_string();
            let cli = Cli::try_parse_from(["sotto", "org", "audit", "org-1", "--limit", &text])
                .expect("positive audit limit should parse");
            assert!(matches!(
                cli.command,
                Some(Command::Org {
                    command: OrgCommand::Audit {
                        limit: Some(parsed),
                        ..
                    }
                }) if parsed == value
            ));
        }

        let cli = Cli::try_parse_from(["sotto", "org", "audit", "org-1"])
            .expect("omitted audit limit should parse");
        assert!(matches!(
            cli.command,
            Some(Command::Org {
                command: OrgCommand::Audit { limit: None, .. }
            })
        ));

        for option in ["--limit=0", "--limit=-1"] {
            let error = match Cli::try_parse_from(["sotto", "org", "audit", "org-1", option]) {
                Ok(_) => panic!("accepted {option}"),
                Err(error) => error,
            };
            let message = error.to_string();
            assert!(message.contains("--limit"), "{option}: {message}");
            assert!(message.contains("1.."), "{option}: {message}");
        }
    }

    #[test]
    fn org_members_json_reports_key_presence_and_omits_the_key() {
        let members = vec![
            MemberInfo {
                user_id: "user-1".into(),
                role: "admin".into(),
                public_key: Some("cHVibGljLWtleQ".into()),
            },
            MemberInfo {
                user_id: "user-2".into(),
                role: "member".into(),
                public_key: None,
            },
            MemberInfo {
                user_id: "quote\"and\\slash".into(),
                role: "member".into(),
                public_key: Some("cHVibGljLWtleQ".into()),
            },
        ];
        let value: serde_json::Value =
            serde_json::from_str(&org_members_json(&members).unwrap()).unwrap();

        assert_eq!(value[0]["user_id"], "user-1");
        assert_eq!(value[0]["role"], "admin");
        assert_eq!(value[0]["has_keys"], true);
        assert_eq!(value[1]["has_keys"], false);
        assert_eq!(value[2]["user_id"], "quote\"and\\slash");

        let first = value[0].as_object().unwrap();
        assert!(first.contains_key("user_id"));
        assert!(first.contains_key("role"));
        assert!(first.contains_key("has_keys"));
        assert!(!first.contains_key("public_key"));

        assert_eq!(org_members_json(&[]).unwrap(), "[]");
    }

    #[test]
    fn cloud_and_share_management_commands_parse_without_local_setup() {
        let cli = Cli::try_parse_from(["sotto", "cloud", "status", "--json"])
            .expect("sotto cloud status --json should parse");
        assert!(matches!(
            cli.command,
            Some(Command::Cloud {
                command: CloudCommand::Status { json: true }
            })
        ));

        let cli =
            Cli::try_parse_from(["sotto", "shares", "ls"]).expect("sotto shares ls should parse");
        assert!(matches!(
            cli.command,
            Some(Command::Shares {
                command: SharesCommand::Ls { json: false }
            })
        ));

        let cli = Cli::try_parse_from(["sotto", "shares", "revoke", "share-token"])
            .expect("sotto shares revoke should parse");
        assert!(matches!(
            cli.command,
            Some(Command::Shares {
                command: SharesCommand::Revoke { token }
            }) if token == "share-token"
        ));
    }

    #[test]
    fn billing_handoff_is_available_for_existing_cloud_billing_accounts() {
        let view = sotto_cli::remote::api::EligibilityView {
            model: "person_eligibility_v1".into(),
            state: "paid".into(),
            deployment_mode: "cloud".into(),
            account_initialized: true,
            billing_available: true,
            paid_through_epoch: Some(1),
            recovery_until_epoch: None,
            export_until_epoch: None,
            actions: sotto_cli::remote::api::EligibilityActions {
                setup: false,
                billing: false,
                export: false,
                revoke: true,
            },
            next_actions: vec!["revoke".into()],
            payer: Some("personal".into()),
        };
        assert_eq!(
            super::billing_handoff_url(Some(&view), "https://app.example"),
            Some("https://app.example/cloud".into())
        );
        assert_eq!(
            super::billing_handoff_url(Some(&view), "javascript:alert(1)"),
            None
        );
        assert_eq!(
            super::billing_handoff_url(
                Some(&view),
                "https://app.example/?redirect=https%3A%2F%2Fevil.example"
            ),
            None
        );
    }

    #[test]
    fn token_ls_json_preserves_metadata_and_null_creator() {
        let tokens = vec![
            MachineTokenInfo {
                token_id: "token-1".into(),
                name: "nightly \"build\" 🚀".into(),
                public_key: "unused".into(),
                created_by: Some("user-1".into()),
                beneficiary_id: Some("user-1".into()),
                beneficiary_status: Some("verified".into()),
                expires_at: Some("2026-01-01T00:00:00Z".into()),
                expires_in_days: Some(14),
            },
            MachineTokenInfo {
                token_id: "token-2".into(),
                name: "backup".into(),
                public_key: "unused".into(),
                created_by: None,
                beneficiary_id: None,
                beneficiary_status: Some("ambiguous".into()),
                expires_at: None,
                expires_in_days: None,
            },
            MachineTokenInfo {
                token_id: "token-3".into(),
                name: "expiring today".into(),
                public_key: "unused".into(),
                created_by: Some("user-2".into()),
                beneficiary_id: Some("user-2".into()),
                beneficiary_status: Some("verified".into()),
                expires_at: Some("2026-01-01T00:00:00Z".into()),
                expires_in_days: Some(0),
            },
        ];
        let value: serde_json::Value =
            serde_json::from_str(&machine_token_list_json(&tokens).unwrap()).unwrap();
        assert_eq!(value[0]["name"], "nightly \"build\" 🚀");
        assert_eq!(value[0]["created_by"], "user-1");
        assert_eq!(value[0]["beneficiary_id"], "user-1");
        assert_eq!(value[0]["beneficiary_status"], "verified");
        assert!(value[1]["created_by"].is_null());
        assert!(value[1]["beneficiary_id"].is_null());
        assert_eq!(value[1]["beneficiary_status"], "ambiguous");
        assert_eq!(machine_token_list_json(&[]).unwrap(), "[]");
        let first = value[0].as_object().unwrap();
        assert_eq!(
            first.get("expires_at"),
            Some(&serde_json::Value::String("2026-01-01T00:00:00Z".into()))
        );
        assert_eq!(
            first.get("expires_in_days"),
            Some(&serde_json::Value::from(14))
        );

        let second = value[1].as_object().unwrap();
        assert_eq!(second.get("expires_at"), Some(&serde_json::Value::Null));
        assert_eq!(
            second.get("expires_in_days"),
            Some(&serde_json::Value::Null)
        );

        let third = value[2].as_object().unwrap();
        assert_eq!(
            third.get("expires_in_days"),
            Some(&serde_json::Value::from(0))
        );
    }

    #[test]
    fn env_ls_json_renders_empty_project() {
        assert_eq!(env_list_json(&[], "dev").unwrap(), "[]");
    }

    #[test]
    fn env_ls_json_marks_active_environment() {
        let environments = vec!["dev".to_string(), "prod".to_string(), "staging".to_string()];
        assert_eq!(
            env_list_json(&environments, "staging").unwrap(),
            r#"[{"active":false,"name":"dev"},{"active":false,"name":"prod"},{"active":true,"name":"staging"}]"#
        );
    }

    #[test]
    fn bare_sotto_parses_as_none_command() {
        let cli = Cli::try_parse_from(["sotto"]).expect("bare sotto should parse");
        assert!(cli.command.is_none());
    }

    #[test]
    fn subcommands_parse_with_omitted_name_for_interactive_fallbacks() {
        let cli =
            Cli::try_parse_from(["sotto", "get"]).expect("sotto get without args should parse");
        assert!(matches!(
            cli.command,
            Some(Command::Get {
                name: None,
                no_copy: false,
                ..
            })
        ));

        let cli = Cli::try_parse_from(["sotto", "get", "--no-copy"])
            .expect("sotto get --no-copy should parse");
        assert!(matches!(
            cli.command,
            Some(Command::Get {
                name: None,
                no_copy: true,
                ..
            })
        ));

        let cli =
            Cli::try_parse_from(["sotto", "reset", "-y"]).expect("sotto reset -y should parse");
        assert!(matches!(cli.command, Some(Command::Reset { yes: true })));

        let cli = Cli::try_parse_from(["sotto", "rm"]).expect("sotto rm without args should parse");
        assert!(matches!(
            cli.command,
            Some(Command::Rm {
                name: None,
                yes: false
            })
        ));

        let cli = Cli::try_parse_from(["sotto", "rm", "-y"]).expect("sotto rm -y should parse");
        assert!(matches!(
            cli.command,
            Some(Command::Rm {
                name: None,
                yes: true
            })
        ));

        let cli =
            Cli::try_parse_from(["sotto", "share"]).expect("sotto share without args should parse");
        assert!(matches!(
            cli.command,
            Some(Command::Share { name: None, .. })
        ));

        let cli = Cli::try_parse_from(["sotto", "env", "use"])
            .expect("sotto env use without args should parse");
        assert!(matches!(
            cli.command,
            Some(Command::Env {
                command: EnvCommand::Use { name: None }
            })
        ));
    }

    /// The child fixtures for [`run_helper`]: `sh` on Unix, `cmd` on Windows. The subject
    /// of these tests is the exit status crossing the `run` boundary, so the child only
    /// has to exit with a known code.
    #[cfg(unix)]
    fn exit_fixture(code: i32) -> (String, Vec<String>) {
        (
            "sh".to_string(),
            vec!["-c".to_string(), format!("exit {code}")],
        )
    }

    #[cfg(windows)]
    fn exit_fixture(code: i32) -> (String, Vec<String>) {
        (
            "cmd".to_string(),
            vec!["/C".to_string(), format!("exit {code}")],
        )
    }

    /// Values the overlay helper injects and the child must receive unchanged: spaces, both
    /// quote kinds, a newline, non-ASCII text and literal dollar-sign text.
    const OVERLAY_LITERALS: [(&str, &str); 4] = [
        ("SOTTO_TEST_ENV_SPACES", "  padded   value  "),
        ("SOTTO_TEST_ENV_QUOTES", "say \"hi\" and 'bye'"),
        ("SOTTO_TEST_ENV_NEWLINE", "first line\nsecond line\n"),
        ("SOTTO_TEST_ENV_LITERAL", "café$HOME-雪"),
    ];

    /// Runs one helper pass in its own process and returns that process's exit status.
    ///
    /// The helper cannot run in the harness: on Unix `exec_or_replace` replaces the
    /// process, which would end the test run, and on Windows it calls `process::exit`.
    /// The wait is bounded so a regression cannot hang the suite, and the `--exact`
    /// filter names the helper below, so renaming that function moves this string too.
    fn run_helper(mode: &str) -> std::process::ExitStatus {
        run_helper_with_environment(mode, &[]).0
    }

    /// Like `run_helper`, with `inherited_environment` set on the helper's own `Command` and
    /// the helper's stderr returned beside its status.
    fn run_helper_with_environment(
        mode: &str,
        inherited_environment: &[(&str, &str)],
    ) -> (std::process::ExitStatus, String) {
        use std::io::Read;

        let mut command = std::process::Command::new(std::env::current_exe().expect("test binary"));
        command
            // `--nocapture`: libtest would otherwise hold the helper's stderr back, and the
            // process replacement discards it.
            .args([
                "--exact",
                "tests::child_exit_status_helper",
                "--ignored",
                "--nocapture",
            ])
            .env("SOTTO_TEST_CHILD_MODE", mode);
        for (name, value) in inherited_environment {
            command.env(name, value);
        }
        let mut child = command
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .expect("spawn the helper process");
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        loop {
            if let Some(status) = child.try_wait().expect("wait for the helper") {
                // The helper writes a few lines at most, so the unread pipe cannot fill first.
                let mut stderr = Vec::new();
                child
                    .stderr
                    .take()
                    .expect("piped stderr")
                    .read_to_end(&mut stderr)
                    .expect("read the helper stderr");
                return (status, String::from_utf8_lossy(&stderr).into_owned());
            }
            if std::time::Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                panic!("the helper process did not finish inside its 30 second bound");
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Child-process mode of the exit-status tests: hand this process over to the real
    /// `sotto run` execution boundary, so the status the parent observes is the child's.
    #[test]
    #[ignore = "helper process for the exit-status tests; re-executed, never run directly"]
    fn child_exit_status_helper() {
        let mode = std::env::var("SOTTO_TEST_CHILD_MODE").expect("helper mode");
        let (program, args, entries) = if mode == "environment-overlay" {
            let mut entries = vec![
                ("SOTTO_TEST_ENV_REPLACE".to_string(), "injected".to_string()),
                ("SOTTO_TEST_ENV_EMPTY".to_string(), String::new()),
            ];
            entries.extend(
                OVERLAY_LITERALS
                    .iter()
                    .map(|(name, value)| (name.to_string(), value.to_string())),
            );
            (
                std::env::current_exe()
                    .expect("test binary")
                    .display()
                    .to_string(),
                vec![
                    "--exact".to_string(),
                    "tests::child_environment_overlay_assertions".to_string(),
                    "--ignored".to_string(),
                ],
                entries,
            )
        } else {
            let code = mode.parse::<i32>().expect("helper mode is an exit code");
            let (program, args) = exit_fixture(code);
            (program, args, Vec::new())
        };
        let mut argv = vec![program];
        argv.extend(args);

        // Success never returns here: the process becomes the child on Unix, and exits
        // with the child's status on Windows.
        let error = run_with_entries(entries, argv)
            .expect_err("the execution boundary must not return on success");
        panic!("the execution boundary returned instead of running the child: {error}");
    }

    #[test]
    fn run_overlays_entries_on_inherited_environment_in_child() {
        // The replaced variable's old value must not occur in the diagnostic's own wording
        // ("overriding inherited environment variable"), or the leak check below proves nothing.
        let mut inherited = vec![
            ("SOTTO_TEST_ENV_KEEP", "inherited"),
            ("SOTTO_TEST_ENV_REPLACE", "inherited-old"),
            ("SOTTO_TEST_ENV_EMPTY", "inherited"),
        ];
        inherited.extend(
            OVERLAY_LITERALS
                .iter()
                .map(|(name, _)| (*name, "inherited")),
        );
        let (status, stderr) = run_helper_with_environment("environment-overlay", &inherited);
        assert_eq!(
            status.code(),
            Some(0),
            "status: {status:?}\nstderr: {stderr}"
        );

        // The diagnostic names the overridden variable, not one that was only inherited, and
        // prints neither the old nor the new value. Other stderr output is not constrained.
        let warning = "warning: overriding inherited environment variable SOTTO_TEST_ENV_REPLACE";
        assert!(
            stderr.lines().any(|line| line == warning),
            "stderr: {stderr}"
        );
        assert!(!stderr.contains("SOTTO_TEST_ENV_KEEP"), "stderr: {stderr}");
        assert!(!stderr.contains("inherited-old"), "stderr: {stderr}");
        assert!(!stderr.contains("injected"), "stderr: {stderr}");
    }

    #[test]
    #[ignore = "helper process environment assertions; re-executed, never run directly"]
    fn child_environment_overlay_assertions() {
        assert_eq!(
            std::env::var("SOTTO_TEST_ENV_KEEP").as_deref(),
            Ok("inherited")
        );
        assert_eq!(
            std::env::var("SOTTO_TEST_ENV_REPLACE").as_deref(),
            Ok("injected")
        );
        assert_eq!(std::env::var("SOTTO_TEST_ENV_EMPTY").as_deref(), Ok(""));
        for (name, value) in OVERLAY_LITERALS {
            assert_eq!(std::env::var(name).as_deref(), Ok(value), "{name}");
        }
    }

    #[test]
    fn child_exit_status_zero_crosses_the_run_boundary() {
        let status = run_helper("0");
        assert_eq!(status.code(), Some(0), "status: {status:?}");
    }

    #[test]
    fn child_exit_status_nonzero_crosses_the_run_boundary() {
        let status = run_helper("42");
        assert_eq!(status.code(), Some(42), "status: {status:?}");
    }

    #[test]
    fn launch_failure_is_an_io_error_and_sotto_exit_code_five() {
        let program = "sotto-test-command-that-does-not-exist";
        let error = exec_or_replace(std::process::Command::new(program), program)
            .expect_err("launching a nonexistent program must fail");
        assert!(matches!(error, Error::Io(_)), "{error}");
        assert_eq!(error.exit_code(), 5);
    }
}
