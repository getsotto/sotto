use super::{
    actions::{prompt_result, ReadContext},
    json, terminal, OwnRequest,
};
use clap::Args;
use inquire::Confirm;
use sotto_cli::{
    agent_approvals::project_root_key,
    broker_grants::Delegation,
    config::Config,
    error::{Error, Result},
    paths,
    store::Store,
};
use uuid::Uuid;

#[derive(Args)]
pub(super) struct DelegateArgs {
    /// Your fulfilled Access request ID.
    request: Uuid,
    /// Parent broker grant in this checkout.
    #[arg(long)]
    grant: Uuid,
    #[arg(long)]
    model: String,
    #[arg(long, value_parser = crate::agent_session_cli::lifetime)]
    ttl: u64,
    #[arg(long)]
    max_requests: u32,
    #[arg(long)]
    max_output_tokens: u32,
    #[arg(long)]
    total_output_tokens: u32,
}

fn eligible(item: &OwnRequest, id: Uuid, environment: &str) -> bool {
    item.id == id && item.environment == environment && item.state == "Fulfilled"
}

pub(super) fn run(
    args: &DelegateArgs,
    ctx: &ReadContext<'_>,
    structured: bool,
    issuer: String,
    subject: String,
) -> Result<()> {
    let (config, root) = Config::discover(&std::env::current_dir()?)?;
    if config.org_id.as_deref() != Some(ctx.org) {
        return Err(Error::Input(
            "select the checkout's exact organisation".into(),
        ));
    }
    let root = root.canonicalize()?;
    let key = project_root_key(&root);
    let project = &config.project_id;
    let data = crate::approval_data_dir(&root)?;
    let store = sotto_cli::agent_approvals::ApprovalStore::open(&data)?;
    let grant = store.broker_check(
        project,
        &key,
        &args.grant.to_string(),
        &args.model,
        args.max_output_tokens,
    )?;
    let vault = Store::open_read_only(&paths::store_file(&data))?;
    let env = vault
        .get_environment(project, &grant.environment)?
        .ok_or_else(|| Error::Input("environment unavailable".into()))?;
    if grant.parent_id.is_some() || !grant.matches_environment(&env) {
        return Err(Error::Input(
            "select a root grant for the current vault".into(),
        ));
    }
    // The organisation-scoped personal list excludes requests visible only to a reviewer.
    let matched = ctx.completed_request(args.request)?;
    if !matched
        .as_ref()
        .is_some_and(|item| eligible(item, args.request, &env.id))
    {
        return Err(Error::Input(
            "a fulfilled request of yours for this exact environment is required".into(),
        ));
    }
    eprintln!(
        "Access {} · organisation {} · request {}",
        ctx.origin.origin().ascii_serialization(),
        ctx.org,
        args.request
    );
    eprintln!(
        "Project {} · environment {} ({})",
        terminal(project),
        terminal(&grant.environment),
        terminal(&env.id)
    );
    eprintln!(
        "Parent {} · {} · entry {} · model {}",
        grant.id,
        grant.provider,
        terminal(&grant.credential),
        terminal(&args.model)
    );
    eprintln!(
        "{} seconds · {} requests · {} output tokens per request · {} total",
        args.ttl, args.max_requests, args.max_output_tokens, args.total_output_tokens
    );
    let access = sotto_cli::broker_grants::AccessBinding {
        issuer,
        subject,
        organisation: ctx.org.to_owned(),
        environment: env.id,
    };
    eprintln!("The delegate shares the parent budget. Each request requires a live grant check with the same Sotto login.");
    if prompt_result(
        Confirm::new("Create this local delegation?")
            .with_default(false)
            .prompt(),
    )? != Some(true)
    {
        return Ok(());
    }
    let keychain = sotto_cli::keychain::OsKeychain::new(crate::KEYCHAIN_SERVICE);
    let client = super::client_builder()
        .no_proxy()
        .https_only(true)
        .retry(reqwest::retry::never())
        .build()
        .map_err(|_| Error::Unavailable("cannot initialise the grant check".into()))?;
    if access.current(&client, &data, &config, &keychain) != Some(true) {
        return Err(Error::Input(
            "cannot confirm a current environment grant with this login and issuer".into(),
        ));
    }
    let child = store.broker_delegate(
        project,
        &key,
        &grant.id,
        Delegation {
            access,
            request_id: args.request,
            model: args.model.clone(),
            ttl_seconds: args.ttl,
            max_requests: args.max_requests,
            max_output_tokens: args.max_output_tokens,
            total_output_tokens: args.total_output_tokens,
        },
    )?;
    if structured {
        return json(&child);
    }
    println!("Delegated grant {}", child.id);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_matching_fulfilled_request_qualifies() {
        let id = Uuid::new_v4();
        let mut item = OwnRequest {
            id,
            environment: "env-id".into(),
            label: "dev".into(),
            state: "Fulfilled".into(),
            submitted_at: String::new(),
        };
        assert!(eligible(&item, id, "env-id"));
        assert!(!eligible(&item, Uuid::new_v4(), "env-id"));
        assert!(!eligible(&item, id, "dev"));
        for state in [
            "Pending",
            "Approved",
            "Access already granted",
            "Closed",
            "Withdrawn",
            "Declined",
            "unknown",
        ] {
            item.state = state.into();
            assert!(!eligible(&item, id, "env-id"));
        }
    }
}
