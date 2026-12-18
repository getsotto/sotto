//! Text-only model requests over private pipes or a federated loopback runner.

use crate::{
    agent_approvals::ApprovalStore,
    broker_grants::Grant,
    commands::App,
    config::Config,
    error::{Error, Result},
    keychain::Keychain,
    paths,
    store::Store,
};
use reqwest::{
    blocking::{Client, Request},
    header::{HeaderValue, AUTHORIZATION},
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    io::{self, BufRead, Read, Write},
    time::Duration,
};
use zeroize::Zeroizing;

const FRAME: u64 = 65536;
const RESPONSE: u64 = 1048576;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Prompt {
    model: String,
    input: String,
    max_output_tokens: u32,
}

struct Broker<'a> {
    client: Client,
    approvals: &'a ApprovalStore,
    project: &'a str,
    root: &'a str,
    id: &'a str,
    deadline: Option<i64>,
}

pub enum Transport<'a> {
    Stdio,
    Github {
        port: u16,
        policy: &'a crate::workload::GithubPolicy,
    },
}

pub fn serve(
    approvals: &ApprovalStore,
    data_dir: &std::path::Path,
    config: &Config,
    root: &str,
    id: &str,
    keychain: &dyn Keychain,
    transport: Transport<'_>,
) -> Result<()> {
    let client = Client::builder()
        .https_only(true)
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .timeout(Duration::from_secs(90))
        .build()
        .map_err(|_| Error::Input("cannot initialise broker transport".into()))?;
    // Keep the database handle while re-reading the selected entry for each request.
    let store = Store::open_read_only(&paths::store_file(data_dir)).ok();
    let dispatch = |line: &[u8], deadline: Option<i64>| {
        let broker = Broker {
            client: client.clone(),
            approvals,
            project: &config.project_id,
            root,
            id,
            deadline,
        };
        if same_context(config, root, data_dir) != Some(true) {
            return json!({"error":"denied"});
        }
        broker.handle_checked(
            line,
            |binding| binding.current(&client, data_dir, config, keychain),
            |grant| {
                lookup(
                    store.as_ref()?,
                    keychain,
                    config,
                    &grant.environment,
                    &grant.credential,
                    &grant.vault_binding,
                )
            },
            |request| {
                let response = broker.client.execute(request).ok()?;
                if !response.status().is_success() {
                    return None;
                }
                read_response(response)
            },
        )
    };
    match transport {
        Transport::Stdio => frames(io::stdin().lock(), io::stdout().lock(), |line| {
            dispatch(line, None)
        })?,
        Transport::Github { port, policy } => {
            policy.validate()?;
            if !approvals
                .broker_list(&config.project_id, root)?
                .iter()
                .any(|g| g.id == id && !g.revoked)
            {
                return Err(Error::Input("unknown or revoked runner grant".into()));
            }
            let mut verifier = crate::workload::Verifier::default();
            let audience = format!("sotto:broker:{id}");
            let policy = policy.clone();
            let data_dir = data_dir.to_owned();
            crate::runner_http::serve(
                port,
                move |token| {
                    verifier
                        .verify(&data_dir, &policy, &audience, token)
                        .ok()
                        .map(|identity| identity.expires_at)
                },
                |expiry, line| dispatch(line, Some(expiry)),
            )?;
        }
    }
    Ok(())
}

fn same_context(config: &Config, root: &str, data_dir: &std::path::Path) -> Option<bool> {
    let (current, path) = Config::discover(&std::env::current_dir().ok()?).ok()?;
    Some(
        current.project_id == config.project_id
            && current.org_id == config.org_id
            && crate::agent_approvals::project_root_key(&path.canonicalize().ok()?) == root
            && paths::data_dir().ok()?.canonicalize().ok()? == data_dir,
    )
}

fn read_response(reader: impl Read) -> Option<Value> {
    let mut bytes = Vec::new();
    reader.take(RESPONSE + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > RESPONSE {
        return None;
    }
    serde_json::from_slice(&bytes).ok()
}

fn frames(
    mut input: impl BufRead,
    mut output: impl Write,
    mut handle: impl FnMut(&[u8]) -> Value,
) -> io::Result<()> {
    let mut line = Vec::new();
    loop {
        line.clear();
        let size = input
            .by_ref()
            .take(FRAME + 1)
            .read_until(b'\n', &mut line)? as u64;
        if size == 0 {
            return Ok(());
        }
        if size > FRAME {
            writeln!(output, "{}", json!({"error":"invalid_request"}))?;
            return output.flush();
        }
        writeln!(output, "{}", handle(&line))?;
        output.flush()?;
    }
}

impl Broker<'_> {
    #[cfg(test)]
    fn handle(
        &self,
        line: &[u8],
        unlock: impl FnOnce(&Grant) -> Option<Zeroizing<Vec<u8>>>,
        send: impl FnOnce(Request) -> Option<Value>,
    ) -> Value {
        self.handle_checked(line, |_| None, unlock, send)
    }

    fn handle_checked(
        &self,
        line: &[u8],
        check: impl FnOnce(&crate::broker_grants::AccessBinding) -> Option<bool>,
        unlock: impl FnOnce(&Grant) -> Option<Zeroizing<Vec<u8>>>,
        send: impl FnOnce(Request) -> Option<Value>,
    ) -> Value {
        match self.dispatch(line, check, unlock, send) {
            Ok(text) => json!({"text":text}),
            Err(code) => json!({"error":code}),
        }
    }

    fn dispatch(
        &self,
        line: &[u8],
        check: impl FnOnce(&crate::broker_grants::AccessBinding) -> Option<bool>,
        unlock: impl FnOnce(&Grant) -> Option<Zeroizing<Vec<u8>>>,
        send: impl FnOnce(Request) -> Option<Value>,
    ) -> std::result::Result<String, &'static str> {
        let p: Prompt = serde_json::from_slice(line).map_err(|_| "invalid_request")?;
        if p.input.is_empty() || p.input.len() > 16384 {
            return Err("invalid_request");
        }
        let grant = self
            .approvals
            .broker_check(
                self.project,
                self.root,
                self.id,
                &p.model,
                p.max_output_tokens,
            )
            .map_err(|_| "denied")?;
        if grant.parent_id.is_some() {
            let binding = self
                .approvals
                .broker_binding(self.id)
                .map_err(|_| "denied")?;
            match check(&binding) {
                Some(true) => {}
                Some(false) => {
                    self.approvals
                        .broker_revoke(self.project, Some(self.root), self.id)
                        .map_err(|_| "unavailable")?;
                    return Err("denied");
                }
                None => return Err("unavailable"),
            }
        }
        let anthropic = match grant.provider.as_str() {
            "openai" => false,
            "anthropic" => true,
            _ => return Err("denied"),
        };
        let key = unlock(&grant).ok_or("unavailable")?;
        if key.is_empty() || !key.iter().all(u8::is_ascii_graphic) {
            return Err("unavailable");
        }
        let secret = std::str::from_utf8(&key).map_err(|_| "unavailable")?;
        let request = if anthropic {
            let mut header = HeaderValue::from_str(secret).map_err(|_| "unavailable")?;
            header.set_sensitive(true);
            self.client
                .post("https://api.anthropic.com/v1/messages")
                .header("x-api-key", header)
                .header("anthropic-version", "2023-06-01")
                .json(&crate::broker_anthropic::body(
                    &p.model,
                    &p.input,
                    p.max_output_tokens,
                ))
        } else {
            let bearer = Zeroizing::new(format!("Bearer {secret}"));
            let mut header = HeaderValue::from_str(&bearer).map_err(|_| "unavailable")?;
            header.set_sensitive(true);
            self.client
                .post("https://api.openai.com/v1/responses")
                .header(AUTHORIZATION, header)
                .json(&crate::broker_openai::body(
                    &p.model,
                    &p.input,
                    p.max_output_tokens,
                ))
        }
        .timeout(Duration::from_secs(90))
        .build()
        .map_err(|_| "unavailable")?;
        // Reserve after preparation. A failed transport might still have incurred a charge.
        self.approvals
            .broker_claim_before(
                self.project,
                self.root,
                self.id,
                &p.model,
                p.max_output_tokens,
                self.deadline,
            )
            .map_err(|_| "denied")?;
        let response = send(request).ok_or("provider_error")?;
        if anthropic {
            crate::broker_anthropic::text(&response)
        } else {
            crate::broker_openai::text(&response)
        }
        .filter(|text| !text.contains(secret))
        .ok_or("provider_error")
    }
}

/// Bind to the environment and its sealed vault key. Entry rotation leaves both intact.
pub fn vault_binding(store: &Store, project: &str, environment: &str) -> Result<String> {
    let env = store
        .get_environment(project, environment)?
        .ok_or_else(|| Error::Input("broker environment is unavailable".into()))?;
    Ok(environment_binding(&env))
}

pub(crate) fn environment_binding(env: &crate::store::Environment) -> String {
    use sha2::{Digest, Sha256};
    let mut digest = Sha256::new();
    digest.update(env.id.as_bytes());
    digest.update([0]);
    digest.update(&env.enc_vault_key);
    format!("{:x}", digest.finalize())
}

fn lookup(
    store: &Store,
    keychain: &dyn Keychain,
    config: &Config,
    environment: &str,
    credential: &str,
    binding: &str,
) -> Option<Zeroizing<Vec<u8>>> {
    // Verify the binding and read the entry from one SQLite snapshot.
    store
        .transaction(|_| {
            if vault_binding(store, &config.project_id, environment)? != binding {
                return Ok(None);
            }
            let mut selected = config.clone();
            selected.environment = environment.to_owned();
            let vault = App::new(store, keychain).vault(&selected)?;
            Ok(vault
                .selected_entries(std::iter::once(credential))?
                .pop()
                .map(|(_, value)| value))
        })
        .ok()
        .flatten()
}

#[cfg(test)]
mod tests;
