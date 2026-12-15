use clap::Subcommand;
use sotto_cli::{
    config::Config,
    error::{Error, Result},
    workload::{GithubPolicy, Verifier, TOKEN_LIMIT},
};
use std::io::{self, Read};
use zeroize::Zeroizing;

#[derive(Subcommand)]
pub enum WorkloadCommand {
    /// Consume one GitHub Actions OIDC token from standard input and print verified run metadata.
    Verify {
        #[command(flatten)]
        policy: GithubPolicy,
        /// Unique relying-party audience beginning with sotto:ci:.
        #[arg(long)]
        audience: String,
    },
}

pub fn run(command: &WorkloadCommand) -> Result<()> {
    let WorkloadCommand::Verify { policy, audience } = command;
    policy.validate()?;
    if !audience
        .strip_prefix("sotto:ci:")
        .is_some_and(|name| !name.trim().is_empty())
    {
        return Err(Error::Input(
            "expected an audience starting with sotto:ci:".into(),
        ));
    }
    let (_, root) = Config::discover(&std::env::current_dir()?)?;
    let root = root.canonicalize()?;
    let mut bytes = Zeroizing::new(Vec::new());
    io::stdin()
        .lock()
        .take(TOKEN_LIMIT as u64 + 3)
        .read_to_end(&mut bytes)?;
    let raw =
        std::str::from_utf8(&bytes).map_err(|_| Error::Input("workload identity denied".into()))?;
    let token = raw
        .strip_suffix("\r\n")
        .or_else(|| raw.strip_suffix('\n'))
        .unwrap_or(raw);
    let identity = Verifier::default().verify(
        || super::open_task_approval_store(&root),
        policy,
        audience,
        token,
    )?;
    println!("{}", serde_json::json!(identity));
    Ok(())
}
