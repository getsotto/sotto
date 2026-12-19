//! Local execution limits. Creating a session neither unlocks the vault nor grants permission.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use clap::Subcommand;
use sotto_cli::agent_approvals::{approval_fingerprint, project_root_key};
use sotto_cli::agent_sessions::{AgentSession, NewSession, SessionState};
use sotto_cli::agent_tasks::TaskManifest;
use sotto_cli::config::Config;
use sotto_cli::error::{Error, Result};
use uuid::Uuid;

mod plan;
mod sequence;

#[derive(Subcommand)]
pub enum SessionCommand {
    /// Limit future launch attempts to a task set in this checkout and environment.
    Create {
        /// Short label identifying the workload.
        #[arg(long)]
        name: String,
        /// Comma-separated list of declared task names.
        #[arg(long, required = true, value_delimiter = ',')]
        tasks: Vec<String>,
        /// Lifetime for new launches, from 1s to 24h.
        #[arg(long, default_value = "30m", value_parser = lifetime)]
        ttl: u64,
        /// Shared launch budget, including failed launches.
        #[arg(long, default_value_t = 25, value_parser = clap::value_parser!(u32).range(1..=10000))]
        max_runs: u32,
        #[arg(long)]
        json: bool,
    },
    /// Run approved tasks in order and revoke their new session afterwards.
    Run {
        /// Short label identifying the workload.
        #[arg(long)]
        name: String,
        /// Comma-separated task names, each listed once in execution order.
        #[arg(long, required = true, value_delimiter = ',')]
        tasks: Vec<String>,
        /// Lifetime for new launches, from 1s to 24h.
        #[arg(long, default_value = "30m", value_parser = lifetime)]
        ttl: u64,
        #[arg(long)]
        json: bool,
    },
    /// Delegate a subset of a session's tasks to a child session.
    Delegate {
        parent: String,
        #[arg(long)]
        name: String,
        #[arg(long, required = true, value_delimiter = ',')]
        tasks: Vec<String>,
        #[arg(long, default_value = "30m", value_parser = lifetime)]
        ttl: u64,
        #[arg(long, value_parser = clap::value_parser!(u32).range(1..=10000))]
        max_runs: u32,
        #[arg(long)]
        json: bool,
    },
    /// Read a JSON worker plan from stdin and create all sessions together.
    Split {
        parent: String,
        /// Return the worker records in plan order.
        #[arg(long)]
        json: bool,
    },
    /// List this checkout's sessions, including expired and revoked sessions.
    Ls {
        #[arg(long)]
        json: bool,
    },
    /// Show the session inventory for this checkout, optionally filtered by --env.
    Fleet {
        #[arg(long)]
        json: bool,
    },
    /// Show a local session and its remaining launch budget.
    Inspect {
        id: String,
        #[arg(long)]
        json: bool,
    },
    /// Show a session's lifecycle state and available launch budget.
    Status {
        #[arg(value_parser = canonical_session_id)]
        id: String,
        /// Poll while active for up to this many seconds (1 to 300).
        #[arg(long, value_name = "SECONDS", value_parser = clap::value_parser!(u64).range(1..=300))]
        wait: Option<u64>,
        #[arg(long)]
        json: bool,
    },
    /// Show recent session events for this checkout, newest first.
    Audit {
        /// Include only events for this exact session UUID.
        #[arg(long, value_parser = canonical_session_id)]
        session: Option<String>,
        /// Number of events to show (1 to 1000).
        #[arg(long, default_value_t = 20, value_parser = clap::value_parser!(u32).range(1..=1000))]
        limit: u32,
        #[arg(long)]
        json: bool,
    },
    /// Preview revocation of selected sessions in one explicit environment.
    RevokeMany {
        /// One to 100 distinct parent or worker UUIDs. Revoking a parent also blocks its workers.
        #[arg(required = true, num_args = 1..=100, value_parser = canonical_session_id)]
        ids: Vec<String>,
        /// Commit all revocations together after validating the selection.
        #[arg(long)]
        apply: bool,
        #[arg(long)]
        json: bool,
    },
    /// Prevent new launches without interrupting running tasks.
    Revoke { id: String },
}

fn canonical_session_id(value: &str) -> std::result::Result<String, String> {
    if Uuid::parse_str(value).is_ok_and(|id| id.to_string() == value) {
        Ok(value.to_owned())
    } else {
        Err("expected a canonical lowercase session UUID".into())
    }
}

pub(crate) fn lifetime(value: &str) -> std::result::Result<u64, String> {
    let bad = || "expected a lifetime from 1s to 24h, for example 30m".to_owned();
    let (digits, scale) = match value.as_bytes().last() {
        Some(b's') => (&value[..value.len() - 1], 1),
        Some(b'm') => (&value[..value.len() - 1], 60),
        Some(b'h') => (&value[..value.len() - 1], 3600),
        _ => return Err(bad()),
    };
    if !digits.bytes().all(|n| n.is_ascii_digit()) {
        return Err(bad());
    }
    digits
        .parse::<u64>()
        .ok()
        .and_then(|n| n.checked_mul(scale))
        .filter(|seconds| (1..=86400).contains(seconds))
        .ok_or_else(bad)
}

fn show(session: &AgentSession) {
    let parent = session.parent_id.as_ref().map_or_else(String::new, |id| {
        format!(
            "  parent {id} ({} shared attempts left)",
            session.parent_remaining_runs.unwrap_or_default()
        )
    });
    println!(
        "{}  {:?}  {:?}  {}/{} attempts used  expires {} ms since Unix epoch  {}  tasks {:?}{parent}",
        session.id,
        session.name,
        session.environment,
        session.runs,
        session.max_runs,
        session.expires_at_ms,
        if session.revoked {
            "revoked"
        } else {
            "not revoked"
        },
        session.tasks
    );
}

pub(super) fn session_spec(
    root: &std::path::Path,
    environment: &str,
    name: &str,
    tasks: &[String],
    ttl: u64,
    max_runs: u32,
) -> Result<NewSession> {
    let manifest = TaskManifest::load_from(root)?;
    let mut selected = BTreeMap::new();
    for name in tasks {
        let task = manifest
            .tasks()
            .iter()
            .find(|t| t.name() == name)
            .ok_or_else(|| Error::Input(format!("unknown task {name:?}")))?;
        if !task.environments().iter().any(|e| e == environment) {
            return Err(Error::Input(format!(
                "task {name:?} does not allow this environment"
            )));
        }
        let fingerprint = approval_fingerprint(
            &manifest.fingerprint_for(name)?,
            &task.resolve_executable(root)?,
        )?;
        if selected.insert(name.clone(), fingerprint).is_some() {
            return Err(Error::Input(format!("duplicate task {name:?}")));
        }
    }
    Ok(NewSession {
        name: name.to_owned(),
        environment: environment.to_owned(),
        tasks: selected,
        ttl_seconds: ttl,
        max_runs,
    })
}

pub fn run(command: &SessionCommand, env: Option<&str>) -> Result<()> {
    let (config, root) = Config::discover(&std::env::current_dir()?)?;
    let root = root.canonicalize()?;
    let key = project_root_key(&root);
    let project = &config.project_id;
    let store = super::open_task_approval_store(&root)?;
    match command {
        SessionCommand::Create {
            name,
            tasks,
            ttl,
            max_runs,
            json,
        } => {
            let environment = env.filter(|s| !s.is_empty()).ok_or_else(|| {
                Error::MissingArgument("session creation requires --env <ENVIRONMENT>".into())
            })?;
            let created = store.create_session(
                project,
                &key,
                session_spec(&root, environment, name, tasks, *ttl, *max_runs)?,
            )?;
            if *json {
                println!("{}", super::to_json(&created)?);
            } else {
                show(&created);
            }
        }
        SessionCommand::Run {
            name,
            tasks,
            ttl,
            json,
        } => {
            let environment = env.filter(|s| !s.is_empty()).ok_or_else(|| {
                Error::MissingArgument("session run requires --env <ENVIRONMENT>".into())
            })?;
            let budget =
                u32::try_from(tasks.len()).map_err(|_| Error::Input("too many tasks".into()))?;
            let spec = session_spec(&root, environment, name, tasks, *ttl, budget)?;
            sequence::run(&root, store, spec, tasks, project, &key, *json)?;
        }
        SessionCommand::Delegate {
            parent,
            name,
            tasks,
            ttl,
            max_runs,
            json,
        } => {
            let environment = env.filter(|s| !s.is_empty()).ok_or_else(|| {
                Error::MissingArgument("session delegation requires --env <ENVIRONMENT>".into())
            })?;
            let spec = session_spec(&root, environment, name, tasks, *ttl, *max_runs)?;
            let mut children = store.delegate_sessions(project, &key, parent, vec![spec])?;
            let child = children
                .pop()
                .ok_or_else(|| Error::Input("session delegation returned no child".into()))?;
            if *json {
                println!("{}", super::to_json(&child)?);
            } else {
                show(&child);
            }
        }
        SessionCommand::Split { parent, json } => {
            let environment = env.filter(|s| !s.is_empty()).ok_or_else(|| {
                Error::MissingArgument("session split requires --env <ENVIRONMENT>".into())
            })?;
            let specs = plan::read_specs(&root, environment)?;
            let workers = store.delegate_sessions(project, &key, parent, specs)?;
            if *json {
                println!("{}", super::to_json(&workers)?);
            } else {
                for worker in &workers {
                    show(worker);
                }
            }
        }
        SessionCommand::Ls { json } => {
            let mut sessions = store.sessions(project, &key)?;
            sessions.retain(|s| env.is_none_or(|e| e == s.environment));
            if *json {
                println!("{}", super::to_json(&sessions)?);
            } else {
                for session in &sessions {
                    show(session);
                }
            }
        }
        SessionCommand::Fleet { json } => {
            let fleet = store.session_fleet(project, &key, env)?;
            if *json {
                println!("{}", super::to_json(&fleet)?);
            } else {
                let counts = fleet.counts;
                println!(
                    "{} active, {} expired, {} exhausted, {} revoked",
                    counts.active, counts.expired, counts.exhausted, counts.revoked,
                );
                for session in fleet.sessions {
                    let parent = session
                        .parent_id
                        .as_deref()
                        .map_or_else(String::new, |id| format!("  parent {id}"));
                    println!(
                        "{:?}  {}  {}  {} attempts left  expires {} ms since Unix epoch{parent}",
                        session.environment,
                        session.session_id,
                        session.state.as_str(),
                        session.remaining_runs,
                        session.expires_at_ms,
                    );
                }
            }
        }
        SessionCommand::Inspect { id, json } => {
            let session = store.inspect_session(project, &key, id)?;
            if *json {
                println!("{}", super::to_json(&session)?);
            } else {
                show(&session);
            }
        }
        SessionCommand::Status { id, wait, json } => {
            let deadline = wait.map(|seconds| Instant::now() + Duration::from_secs(seconds));
            let status = loop {
                let status = store.session_status(project, &key, id)?;
                let Some(deadline) = deadline else {
                    break status;
                };
                let remaining = deadline.saturating_duration_since(Instant::now());
                if status.state != SessionState::Active || remaining.is_zero() {
                    break status;
                }
                std::thread::sleep(remaining.min(Duration::from_millis(250)));
            };
            if *json {
                println!("{}", super::to_json(&status)?);
            } else {
                let parent = status
                    .parent_id
                    .as_deref()
                    .map_or_else(String::new, |id| format!("  parent {id}"));
                println!(
                    "{}  {}  {} attempts left  expires {} ms since Unix epoch{parent}",
                    status.session_id,
                    status.state.as_str(),
                    status.remaining_runs,
                    status.expires_at_ms,
                );
            }
        }
        SessionCommand::Audit {
            session,
            limit,
            json,
        } => {
            let entries =
                store.session_audit(project, &key, session.as_deref(), *limit as usize)?;
            if *json {
                println!("{}", super::to_json(&entries)?);
            } else {
                for entry in entries {
                    print!(
                        "{}  {} ms since Unix epoch  {:?}  session {:?}",
                        entry.id, entry.at_ms, entry.kind, entry.session_id
                    );
                    if let Some(parent) = entry.parent_id {
                        print!("  parent {parent:?}");
                    }
                    if let Some(task) = entry.task {
                        print!("  task {task:?} (launch budget charged)");
                    }
                    println!();
                }
            }
        }
        SessionCommand::RevokeMany { ids, apply, json } => {
            let environment = env.filter(|s| !s.trim().is_empty()).ok_or_else(|| {
                Error::MissingArgument("session revoke-many requires --env <ENVIRONMENT>".into())
            })?;
            let targets = store.revoke_many(project, &key, environment, ids, *apply)?;
            if *json {
                println!(
                    "{}",
                    super::to_json(&serde_json::json!({
                        "version": 1,
                        "environment": environment,
                        "applied": apply,
                        "targets": targets,
                    }))?
                );
            } else {
                if !apply {
                    println!("Preview only. Repeat with --apply to revoke these sessions.");
                }
                println!("Environment {environment:?}. Revoking a parent also blocks its workers.");
                for target in targets {
                    let action = if target.already_revoked {
                        "already revoked"
                    } else if *apply {
                        "revoked"
                    } else {
                        "would revoke"
                    };
                    println!("{}  {action}", target.session_id);
                }
            }
        }
        SessionCommand::Revoke { id } => {
            store.revoke_session(project, &key, id)?;
            eprintln!("revoked execution session {id:?}");
        }
    }
    Ok(())
}
