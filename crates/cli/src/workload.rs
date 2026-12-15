//! Single-use workload identities issued by GitHub Actions for direct branch pushes.

use crate::{
    agent_approvals::ApprovalStore,
    error::{Error, Result},
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};
use reqwest::blocking::Client;
use ring::signature::{RsaPublicKeyComponents, RSA_PKCS1_2048_8192_SHA256};
use serde::{Deserialize, Serialize};
use std::{
    io::Read,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub const TOKEN_LIMIT: usize = 16 * 1024;
const ISSUER: &str = "https://token.actions.githubusercontent.com";
const JWKS: &str = "https://token.actions.githubusercontent.com/.well-known/jwks";

#[derive(clap::Args)]
pub struct GithubPolicy {
    /// Immutable GitHub repository ID.
    #[arg(long)]
    repository_id: u64,
    /// Immutable GitHub organisation or user ID.
    #[arg(long)]
    owner_id: u64,
    /// Exact owner/repo/.github/workflows/file.yml@refs/heads/branch.
    #[arg(long)]
    workflow_ref: String,
}

impl GithubPolicy {
    pub fn validate(&self) -> Result<()> {
        let (path, branch) = self
            .workflow_ref
            .split_once("@refs/heads/")
            .ok_or_else(denied)?;
        let parts: Vec<_> = path.split('/').collect();
        if self.repository_id == 0
            || self.owner_id == 0
            || parts.len() != 5
            || parts.iter().any(|s| s.is_empty())
            || parts[2..4] != [".github", "workflows"]
            || !(parts[4].ends_with(".yml") || parts[4].ends_with(".yaml"))
            || branch.is_empty()
            || self.workflow_ref.contains('*')
            || self.workflow_ref.chars().any(char::is_control)
        {
            return Err(Error::Input(
                "expected positive GitHub IDs and an exact branch workflow ref".into(),
            ));
        }
        Ok(())
    }
}

#[derive(Deserialize)]
struct Header {
    alg: String,
    kid: String,
    #[serde(default)]
    crit: Vec<String>,
}

#[derive(Deserialize)]
struct KeySet {
    keys: Vec<Key>,
}
#[derive(Deserialize)]
struct Key {
    kid: String,
    kty: String,
    alg: String,
    #[serde(rename = "use")]
    usage: String,
    n: String,
    e: String,
}

#[derive(Deserialize)]
struct Claims {
    iss: String,
    aud: String,
    jti: String,
    iat: i64,
    nbf: i64,
    exp: i64,
    repository_id: String,
    repository_owner_id: String,
    workflow_ref: String,
    #[serde(rename = "ref")]
    git_ref: String,
    event_name: String,
    job_workflow_ref: Option<String>,
    run_id: String,
    run_attempt: String,
}

#[derive(Serialize)]
pub struct Identity {
    repository_id: u64,
    owner_id: u64,
    workflow_ref: String,
    run_id: u64,
    run_attempt: u64,
    pub expires_at: i64,
}

fn denied() -> Error {
    Error::Input("workload identity denied".into())
}

fn decode<T: serde::de::DeserializeOwned>(part: &str) -> Option<T> {
    serde_json::from_slice(&B64.decode(part).ok()?).ok()
}

struct Token<'a> {
    signed: &'a str,
    kid: String,
    payload: &'a str,
    signature: Vec<u8>,
}
impl<'a> Token<'a> {
    fn parse(raw: &'a str) -> Option<Self> {
        if raw.len() > TOKEN_LIMIT {
            return None;
        }
        let (signed, sig) = raw.rsplit_once('.')?;
        let (head, payload) = signed.split_once('.')?;
        let header: Header = decode(head)?;
        if header.alg != "RS256"
            || header.kid.is_empty()
            || !header.crit.is_empty()
            || payload.contains('.')
        {
            return None;
        }
        Some(Self {
            signed,
            kid: header.kid,
            payload,
            signature: B64.decode(sig).ok()?,
        })
    }

    fn authenticate(&self, keys: &KeySet) -> Option<Claims> {
        let mut matching = keys.keys.iter().filter(|key| key.kid == self.kid);
        let key = matching.next()?;
        if matching.next().is_some() || key.kty != "RSA" || key.alg != "RS256" || key.usage != "sig"
        {
            return None;
        }
        RsaPublicKeyComponents {
            n: B64.decode(&key.n).ok()?,
            e: B64.decode(&key.e).ok()?,
        }
        .verify(
            &RSA_PKCS1_2048_8192_SHA256,
            self.signed.as_bytes(),
            &self.signature,
        )
        .ok()?;
        decode(self.payload)
    }
}

fn positive(value: &str) -> Option<u64> {
    value
        .parse::<u64>()
        .ok()
        .filter(|n| *n > 0 && n.to_string() == value)
}

impl Claims {
    fn check(&self, policy: &GithubPolicy, audience: &str, now: i64) -> Option<Identity> {
        let (_, branch) = policy.workflow_ref.split_once("@refs/heads/")?;
        if self.iss != ISSUER
            || self.aud != audience
            || audience.is_empty()
            || self.jti.is_empty()
            || self.iat > now
            || self.nbf > now
            || self.exp <= now
            || self.exp.checked_sub(self.iat)? > 600
            || self.event_name != "push"
            || self.workflow_ref != policy.workflow_ref
            || self.git_ref.strip_prefix("refs/heads/") != Some(branch)
            || self
                .job_workflow_ref
                .as_ref()
                .is_some_and(|job| job != &policy.workflow_ref)
            || positive(&self.repository_id)? != policy.repository_id
            || positive(&self.repository_owner_id)? != policy.owner_id
        {
            return None;
        }
        Some(Identity {
            repository_id: policy.repository_id,
            owner_id: policy.owner_id,
            workflow_ref: self.workflow_ref.clone(),
            run_id: positive(&self.run_id)?,
            run_attempt: positive(&self.run_attempt)?,
            expires_at: self.exp,
        })
    }
}

/// Cache only the issuer's public keys. Unknown keys fail closed until the next refresh.
#[derive(Default)]
pub struct Verifier {
    keys: Option<(Instant, KeySet)>,
}

impl Verifier {
    /// Open the replay store only after signature and policy checks have succeeded.
    pub fn verify<S: std::borrow::Borrow<ApprovalStore>>(
        &mut self,
        open_store: impl FnOnce() -> Result<S>,
        policy: &GithubPolicy,
        audience: &str,
        raw: &str,
    ) -> Result<Identity> {
        policy.validate()?;
        let token = Token::parse(raw).ok_or_else(denied)?;
        if !self
            .keys
            .as_ref()
            .is_some_and(|(when, _)| when.elapsed() < Duration::from_secs(60))
        {
            let keys = fetch_keys().ok_or_else(denied)?;
            self.keys = Some((Instant::now(), keys));
        }
        let (_, keys) = self.keys.as_ref().ok_or_else(denied)?;
        let claims = token.authenticate(keys).ok_or_else(denied)?;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| denied())?
            .as_secs();
        let identity = claims
            .check(policy, audience, now as i64)
            .ok_or_else(denied)?;
        open_store()?
            .borrow()
            .consume_workload(&claims.jti, claims.exp)
            .map_err(|_| denied())?;
        Ok(identity)
    }
}

fn fetch_keys() -> Option<KeySet> {
    let client = Client::builder()
        .https_only(true)
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .build()
        .ok()?;
    let response = client
        .get(JWKS)
        .timeout(Duration::from_secs(10))
        .send()
        .ok()?;
    if !response.status().is_success() {
        return None;
    }
    let mut buffer = Vec::new();
    response.take(65537).read_to_end(&mut buffer).ok()?;
    if buffer.len() > 65536 {
        return None;
    }
    serde_json::from_slice(&buffer).ok()
}

#[cfg(test)]
mod tests;
