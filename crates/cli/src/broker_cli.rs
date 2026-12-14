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
    /// Show grant limits and reservations for this checkout as JSON.
    Ls,
    /// Prevent further dispatches, including from running brokers.
    Revoke { id: String },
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
    let store = super::open_task_approval_store(&root)?;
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
            let grant = store.broker_create(
                project,
                &key,
                Policy {
                    provider: provider.clone(),
                    credential: credential.clone(),
                    models: models.clone(),
                    environment: environment.into(),
                    ttl_seconds: *ttl,
                    max_requests: *max_requests,
                    max_output_tokens: *max_output_tokens,
                    total_output_tokens: *total_output_tokens,
                },
            )?;
            println!("{}", serde_json::json!(grant));
        }
        BrokerCommand::Ls => println!("{}", serde_json::json!(store.broker_list(project, &key)?)),
        BrokerCommand::Revoke { id } => store.broker_revoke(project, &key, id)?,
        BrokerCommand::Serve { grant } => broker::serve(
            &store,
            &config,
            &key,
            grant,
            &OsKeychain::new(super::KEYCHAIN_SERVICE),
        )?,
    }
    Ok(())
}
