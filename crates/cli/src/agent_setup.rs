use std::io::{self, Write};
use std::path::Path;

use clap::{Subcommand, ValueEnum};
use serde_json::json;
use sotto_cli::agent_tasks::TaskManifest;
use sotto_cli::config::Config;
use sotto_cli::error::{Error, Result};
use sotto_cli::paths::{data_dir_override, DATA_DIR_ENV};

#[derive(Subcommand)]
pub enum AgentCommand {
    /// Print local MCP configuration for the current Sotto project.
    #[command(
        after_help = "Run from a Sotto project or one of its subdirectories. Review the output before applying it. This command leaves the vault and host configuration untouched.\n\nFor Codex, merge the entry into the project’s .codex/config.toml.\nFor Claude Code, review and run the printed command in a POSIX-compatible shell.\nFor VS Code, open the discovered project root as a local, single-folder workspace and merge the entry into .vscode/mcp.json."
    )]
    Setup { host: Host },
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
        AgentCommand::Setup { host } => print_setup(*host, &root),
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

fn print_setup(host: Host, root: &Path) -> Result<()> {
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

fn render(host: Host, executable: &str, root: &str, data: Option<&str>) -> Result<String> {
    match host {
        Host::Codex => {
            let mut server = json!({ "command": executable, "args": ["mcp"], "cwd": root });
            if let Some(data) = data {
                server["env"] = json!({ (DATA_DIR_ENV): data });
            }
            toml::to_string(&json!({ "mcp_servers": { "sotto": server } }))
                .map_err(|error| Error::Io(format!("serialising Codex configuration: {error}")))
        }
        Host::Claude => {
            let env = data.map_or_else(String::new, |data| {
                format!(" --env {}", shell_quote(&format!("{DATA_DIR_ENV}={data}")))
            });
            Ok(format!(
                "cd {} && claude mcp add --scope local --transport stdio sotto{env} -- {} mcp",
                shell_quote(root),
                shell_quote(executable),
            ))
        }
        Host::VsCode => {
            if executable.contains("${") || data.is_some_and(|path| path.contains("${")) {
                return Err(Error::Input(
                    "VS Code may expand variable references in executable and data directory paths"
                        .into(),
                ));
            }
            let mut server = json!({
                "type": "stdio",
                "command": executable,
                "args": ["mcp"],
                "cwd": "${workspaceFolder}",
            });
            if let Some(data) = data {
                server["env"] = json!({ (DATA_DIR_ENV): data });
            }
            serde_json::to_string_pretty(&json!({ "servers": { "sotto": server } }))
                .map_err(|error| Error::Io(format!("serialising VS Code configuration: {error}")))
        }
    }
}

fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}
