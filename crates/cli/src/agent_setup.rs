use std::io::{self, Write};
use std::path::{Path, PathBuf};

use clap::{Subcommand, ValueEnum};
use serde_json::json;
use sotto_cli::agent_tasks::TaskManifest;
use sotto_cli::config::Config;
use sotto_cli::error::{Error, Result};
use sotto_cli::paths::{data_dir_override, DATA_DIR_ENV};
use uuid::Uuid;

#[derive(Subcommand)]
pub enum AgentCommand {
    /// Print local MCP configuration for the current Sotto project.
    #[command(
        after_help = "Run from a Sotto project or one of its subdirectories. Review the output before applying it. This command leaves the vault and host configuration untouched.\n\nFor Codex, merge the entry into the project’s .codex/config.toml.\nFor Claude Code, review and run the printed command in a POSIX-compatible shell.\nFor VS Code, open the discovered project root as a local, single-folder workspace and merge the entry into .vscode/mcp.json.\nFor Gemini CLI, merge the entry into .gemini/settings.json.\nFor claude-project, review the entry before adding it to .mcp.json in the project root.\nFor stdio, launch the JSON command with the literal args, cwd and optional env. Do not use a shell."
    )]
    Setup {
        host: Host,
        /// Pin the host to a canonical session UUID.
        #[arg(long, value_name = "UUID", conflicts_with = "worker_file")]
        session: Option<String>,
        /// Read the worker UUID from this absolute path at MCP startup.
        #[arg(long, value_name = "ABSOLUTE_PATH")]
        worker_file: Option<PathBuf>,
    },
    /// Check the local Sotto project and task manifest.
    #[command(
        after_help = "Checks project discovery and sotto.tasks.toml from the current directory or a subdirectory. Reports whether the manifest is valid. Host configuration, vault state and task execution are outside this check."
    )]
    Doctor,
}

#[derive(Clone, Copy, ValueEnum)]
pub enum Host {
    Codex,
    Claude,
    #[value(name = "vscode")]
    VsCode,
    Gemini,
    ClaudeProject,
    Stdio,
}

pub fn run(command: &AgentCommand) -> Result<()> {
    let cwd = std::env::current_dir()
        .map_err(|error| Error::Io(format!("resolving current directory: {error}")))?;
    let (_, root) = Config::discover(&cwd).map_err(|error| match error {
        // TOML diagnostics can quote the contents of a malformed configuration.
        Error::Config(_) => Error::Config("invalid project configuration in sotto.toml".into()),
        error => error,
    })?;
    match command {
        AgentCommand::Setup {
            host,
            session,
            worker_file,
        } => print_setup(*host, &root, session.as_deref(), worker_file.as_deref()),
        AgentCommand::Doctor => doctor(&root),
    }
}

fn doctor(root: &Path) -> Result<()> {
    TaskManifest::load_from(root).map_err(|error| match error {
        Error::Config(_) => {
            Error::Config("invalid sotto.tasks.toml. Run `sotto task validate` for details".into())
        }
        error => error,
    })?;
    println!("Valid project configuration and task manifest in {root:?}");
    Ok(())
}

fn print_setup(
    host: Host,
    root: &Path,
    session: Option<&str>,
    worker_file: Option<&Path>,
) -> Result<()> {
    let mut args = vec!["mcp"];
    if let Some(session) = session {
        if !Uuid::parse_str(session).is_ok_and(|id| id.to_string() == session) {
            return Err(Error::Input("Session must be a canonical UUID".into()));
        }
        args.extend(["--session", session]);
    } else if let Some(path) = worker_file {
        let canonical_root = std::fs::canonicalize(root)
            .map_err(|error| Error::Io(format!("resolving project root: {error}")))?;
        crate::mcp_worker_file::read_id(path, &canonical_root)?;
        args.extend(["--worker-file", path_text(path)?]);
    }

    let executable = std::env::current_exe()
        .map_err(|error| Error::Io(format!("resolving Sotto executable: {error}")))?;
    // Relative overrides are interpreted from the invoking directory, before the host changes cwd.
    let data = data_dir_override()?
        .map(std::path::absolute)
        .transpose()
        .map_err(|error| Error::Io(format!("resolving data directory: {error}")))?;

    if let Some(dir) = &data {
        let canonical_root = std::fs::canonicalize(root)
            .map_err(|error| Error::Io(format!("resolving project root: {error}")))?;
        crate::ensure_approval_data_dir_outside_project(dir, &canonical_root)?;
        match std::fs::metadata(dir) {
            Ok(metadata) if !metadata.is_dir() => {
                return Err(Error::Input(format!(
                    "{DATA_DIR_ENV} must name a directory"
                )));
            }
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(Error::Io(format!("checking data directory: {error}"))),
        }
    }

    let root = path_text(root)?;
    let config = render(
        host,
        path_text(&executable)?,
        root,
        data.as_deref().map(path_text).transpose()?,
        &args,
    )?;
    if matches!(host, Host::VsCode) {
        eprintln!("Open {root:?} as a local, single-folder workspace in VS Code.");
    }
    writeln!(io::stdout().lock(), "{}", config.trim_end_matches('\n'))
        .map_err(|error| Error::Io(format!("writing host configuration: {error}")))
}

fn path_text(path: &Path) -> Result<&str> {
    path.to_str()
        .ok_or_else(|| Error::Input("host configuration requires UTF-8 paths".into()))
}

fn render(
    host: Host,
    executable: &str,
    root: &str,
    data: Option<&str>,
    args: &[&str],
) -> Result<String> {
    let mut server = json!({ "command": executable, "args": args });
    if let Some(data) = data {
        server["env"] = json!({ (DATA_DIR_ENV): data });
    }
    let mut paths = std::iter::once(executable)
        .chain(data)
        .chain(args.iter().copied());
    let json = match host {
        Host::Codex => {
            server["cwd"] = json!(root);
            return toml::to_string(&json!({ "mcp_servers": { "sotto": server } }))
                .map_err(|error| Error::Io(format!("serialising Codex configuration: {error}")));
        }
        Host::Gemini => {
            // Gemini expands bare and braced variables, plus percent syntax on Windows.
            if paths
                .chain([root])
                .any(|path| path.contains('$') || (cfg!(windows) && path.contains('%')))
            {
                return Err(Error::Input(
                    "Gemini CLI may expand variable references in MCP paths".into(),
                ));
            }
            server["cwd"] = json!(root);
            json!({ "mcpServers": { "sotto": server } })
        }
        Host::ClaudeProject | Host::VsCode => {
            let vscode = matches!(host, Host::VsCode);
            if paths.any(|path| path.contains("${")) {
                let name = if vscode { "VS Code" } else { "Claude Code" };
                return Err(Error::Input(format!(
                    "{name} may expand variable references in MCP paths"
                )));
            }
            server["type"] = json!("stdio");
            if vscode {
                server["cwd"] = json!("${workspaceFolder}");
                json!({ "servers": { "sotto": server } })
            } else {
                json!({ "mcpServers": { "sotto": server } })
            }
        }
        Host::Stdio => {
            server["cwd"] = json!(root);
            server
        }
        Host::Claude => {
            // Shell quoting only protects the registration command, not host expansion.
            if std::iter::once(executable)
                .chain(data)
                .chain(args.iter().copied())
                .any(|value| value.contains("${"))
            {
                return Err(Error::Input(
                    "Claude Code may expand variable references in MCP paths".into(),
                ));
            }
            let env = data.map_or_else(String::new, |data| {
                format!(" --env {}", shell_quote(&format!("{DATA_DIR_ENV}={data}")))
            });
            let args = args
                .iter()
                .map(|&arg| match arg {
                    "mcp" | "--session" | "--worker-file" => arg.to_owned(),
                    _ => shell_quote(arg),
                })
                .collect::<Vec<_>>()
                .join(" ");
            return Ok(format!(
                "cd {} && claude mcp add --scope local --transport stdio sotto{env} -- {} {args}",
                shell_quote(root),
                shell_quote(executable),
            ));
        }
    };
    serde_json::to_string_pretty(&json)
        .map_err(|error| Error::Io(format!("serialising MCP configuration: {error}")))
}

fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}
