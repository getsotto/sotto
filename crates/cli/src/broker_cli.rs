use clap::Subcommand;
use sotto_cli::{
    agent_approvals::project_root_key,
    broker,
    broker_grants::Policy,
    config::Config,
    error::{Error, Result},
    keychain::OsKeychain,
};

#[derive(Subcommand)]
pub enum BrokerCommand {
    /// Authorise a model provider to use a named vault entry in an explicit --env.
    Grant {
        #[arg(long)]
        provider: String,
        /// Vault entry name. Never supply the API key itself.
        #[arg(long)]
        credential: String,
        #[arg(long, value_delimiter = ',', required = true)]
        models: Vec<String>,
        #[arg(long, value_parser = super::agent_session_cli::lifetime)]
        ttl: u64,
        #[arg(long)]
        max_requests: u32,
        #[arg(long)]
        max_output_tokens: u32,
        #[arg(long)]
        total_output_tokens: u32,
    },
    /// Summarise local reservations and remaining limits by provider as JSON.
    Usage,
    /// Show grant limits and reservations for this checkout as JSON.
    Ls,
    /// Prevent further dispatches, including from running brokers.
    Revoke {
        id: String,
        /// Revoke by project and grant ID after the original checkout has moved.
        #[arg(long)]
        moved: bool,
    },
    /// Lower a root grant’s lifetime limits without resetting its reservations.
    Tighten {
        id: String,
        #[arg(long, required_unless_present = "total_output_tokens")]
        max_requests: Option<u32>,
        #[arg(long)]
        total_output_tokens: Option<u32>,
    },
    /// Run one GitHub Actions grant on loopback behind a trusted HTTPS proxy.
    Runner {
        #[arg(long)]
        grant: String,
        #[arg(long, value_parser = clap::value_parser!(u16).range(1..))]
        port: u16,
        #[command(flatten)]
        policy: sotto_cli::workload::GithubPolicy,
    },
    /// Serve one grant on the trusted host. Expose only the pipes to the sandbox.
    Serve {
        #[arg(long)]
        grant: String,
    },
}

pub fn run(command: &BrokerCommand, env: Option<&str>) -> Result<()> {
    let (config, root) = Config::discover(&std::env::current_dir()?)?;
    let root = root.canonicalize()?;
    let key = project_root_key(&root);
    let project = &config.project_id;
    let data_dir = super::approval_data_dir(&root)?;
    let store = sotto_cli::agent_approvals::ApprovalStore::open(&data_dir)?;
    match command {
        BrokerCommand::Grant {
            provider,
            credential,
            models,
            ttl,
            max_requests,
            max_output_tokens,
            total_output_tokens,
        } => {
            let environment =
                env.ok_or_else(|| Error::MissingArgument("broker grant requires --env".into()))?;
            let vault =
                sotto_cli::store::Store::open_read_only(&sotto_cli::paths::store_file(&data_dir))?;
            let vault_binding = broker::vault_binding(&vault, project, environment)?;
            let grant = store.broker_create(
                project,
                &key,
                Policy {
                    provider: provider.clone(),
                    credential: credential.clone(),
                    models: models.clone(),
                    environment: environment.into(),
                    vault_binding,
                    ttl_seconds: *ttl,
                    max_requests: *max_requests,
                    max_output_tokens: *max_output_tokens,
                    total_output_tokens: *total_output_tokens,
                },
            )?;
            println!("{}", serde_json::json!(grant));
        }
        BrokerCommand::Usage => {
            println!("{}", serde_json::json!(store.broker_usage(project, &key)?));
        }
        BrokerCommand::Ls => println!("{}", serde_json::json!(store.broker_list(project, &key)?)),
        BrokerCommand::Revoke { id, moved } => {
            store.broker_revoke(project, (!moved).then_some(key.as_str()), id)?
        }
        BrokerCommand::Tighten {
            id,
            max_requests,
            total_output_tokens,
        } => store.broker_tighten(project, &key, id, *max_requests, *total_output_tokens)?,
        BrokerCommand::Serve { grant } | BrokerCommand::Runner { grant, .. } => broker::serve(
            &store,
            &data_dir,
            &config,
            &key,
            grant,
            &OsKeychain::new(super::KEYCHAIN_SERVICE),
            match command {
                BrokerCommand::Runner { port, policy, .. } => broker::Transport::Github {
                    port: *port,
                    policy,
                },
                _ => broker::Transport::Stdio,
            },
        )?,
    }
    Ok(())
}
