//! Project-scoped broker grants and their request and output token allowances.

use std::collections::BTreeSet;
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{params, Connection, OptionalExtension, Row, Transaction, TransactionBehavior};
use serde::Serialize;
use uuid::Uuid;

use crate::agent_approvals::ApprovalStore;
use crate::error::{Error, Result};

mod access;
pub use access::AccessBinding;
mod budget;
mod delegation;
pub use delegation::Delegation;
mod usage;
pub use usage::{Metrics, ProviderUsage, UsageReport};
#[cfg(test)]
mod delegation_tests;

pub struct Policy {
    pub provider: String,
    /// Name of the credential in the vault.
    pub credential: String,
    pub environment: String,
    pub vault_binding: String,
    pub models: Vec<String>,
    pub ttl_seconds: u64,
    pub max_requests: u32,
    pub max_output_tokens: u32,
    pub total_output_tokens: u32,
}

#[derive(Clone, Debug, Serialize)]
pub struct Grant {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub access_request_id: Option<String>,
    pub provider: String,
    pub credential: String,
    pub environment: String,
    pub models: Vec<String>,
    #[serde(skip)]
    pub(crate) vault_binding: String,
    pub expires_at_ms: i64,
    pub revoked: bool,
    pub max_requests: u32,
    pub requests: u32,
    pub max_output_tokens: u32,
    pub total_output_tokens: u32,
    pub reserved_output_tokens: u32,
}

impl Grant {
    pub fn matches_environment(&self, env: &crate::store::Environment) -> bool {
        self.environment == env.name
            && self.vault_binding == crate::broker::environment_binding(env)
    }
}

const GRANT_COLUMNS: &str =
    "id, provider, credential, environment, expires_at_ms, revoked, max_requests, requests,
     max_output_tokens, total_output_tokens, reserved_output_tokens, vault_binding";

impl ApprovalStore {
    pub fn broker_create(&self, project: &str, root: &str, policy: Policy) -> Result<Grant> {
        if project.is_empty() || root.is_empty() || !valid_policy(&policy) {
            return Err(Error::Input("invalid broker grant policy".into()));
        }

        let transaction =
            Transaction::new_unchecked(&self.connection, TransactionBehavior::Immediate)?;
        initialise_schema(&transaction)?;
        let grant = Grant {
            parent_id: None,
            access_request_id: None,
            id: Uuid::new_v4().to_string(),
            provider: policy.provider,
            credential: policy.credential,
            environment: policy.environment,
            vault_binding: policy.vault_binding,
            models: policy.models,
            expires_at_ms: now_ms()? + policy.ttl_seconds as i64 * 1_000,
            revoked: false,
            max_requests: policy.max_requests,
            requests: 0,
            max_output_tokens: policy.max_output_tokens,
            total_output_tokens: policy.total_output_tokens,
            reserved_output_tokens: 0,
        };
        transaction.execute(
            "INSERT INTO broker_grants
             (id, project_id, project_root, provider, credential, environment, expires_at_ms,
              max_requests, max_output_tokens, total_output_tokens, vault_binding)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                grant.id,
                project,
                root,
                grant.provider,
                grant.credential,
                grant.environment,
                grant.expires_at_ms,
                grant.max_requests,
                grant.max_output_tokens,
                grant.total_output_tokens,
                grant.vault_binding
            ],
        )?;
        for (position, model) in grant.models.iter().enumerate() {
            transaction.execute(
                "INSERT INTO broker_grant_models (grant_id, position, model) VALUES (?1, ?2, ?3)",
                params![grant.id, position as i64, model],
            )?;
        }
        transaction.commit()?;
        Ok(grant)
    }

    pub fn broker_list(&self, project: &str, root: &str) -> Result<Vec<Grant>> {
        initialise_schema(&self.connection)?;
        let mut statement = self.connection.prepare(&format!(
            "SELECT {GRANT_COLUMNS} FROM broker_grants
             WHERE project_id = ?1 AND project_root = ?2 ORDER BY expires_at_ms, id"
        ))?;
        let mut grants = statement
            .query_map(params![project, root], read_grant)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut children = Vec::new();
        for grant in &mut grants {
            load_models(&self.connection, grant)?;
            children.extend(delegation::children(&self.connection, grant)?);
        }
        grants.extend(children);
        Ok(grants)
    }

    /// Only explicit recovery after a checkout move omits the original root.
    pub fn broker_revoke(&self, project: &str, root: Option<&str>, id: &str) -> Result<()> {
        initialise_schema(&self.connection)?;
        let changed = self.connection.execute(
            "UPDATE broker_grants SET revoked = 1
             WHERE project_id = ?1 AND (?2 IS NULL OR project_root = ?2) AND id = ?3",
            params![project, root, id],
        )?;
        if changed != 0 {
            return Ok(());
        }
        // Keep legacy children revocable during a rolling upgrade.
        for table in ["broker_online_delegations", "broker_delegations"] {
            if self.connection.execute(
                &format!("UPDATE {table} SET revoked=1 WHERE id=?3 AND parent_id IN
                    (SELECT id FROM broker_grants WHERE project_id=?1 AND (?2 IS NULL OR project_root=?2))"),
                params![project, root, id],
            )? != 0 {
                return Ok(());
            }
        }
        Err(unavailable())
    }

    pub fn broker_check(
        &self,
        project: &str,
        root: &str,
        id: &str,
        model: &str,
        tokens: u32,
    ) -> Result<Grant> {
        initialise_schema(&self.connection)?;
        check_grant(&self.connection, project, root, id, model, tokens)
    }

    pub fn broker_claim(
        &self,
        project: &str,
        root: &str,
        id: &str,
        model: &str,
        tokens: u32,
    ) -> Result<Grant> {
        self.broker_claim_before(project, root, id, model, tokens, None)
    }

    pub(crate) fn broker_claim_before(
        &self,
        project: &str,
        root: &str,
        id: &str,
        model: &str,
        tokens: u32,
        deadline: Option<i64>,
    ) -> Result<Grant> {
        let transaction =
            Transaction::new_unchecked(&self.connection, TransactionBehavior::Immediate)?;
        initialise_schema(&transaction)?;
        let mut grant = check_grant(&transaction, project, root, id, model, tokens)?;
        // Recheck identity expiry after vault preparation and any wait for the writer lock.
        if let Some(expiry) = deadline {
            if now_ms()? / 1000 >= expiry {
                return Err(unavailable());
            }
        }
        grant.requests += 1;
        grant.reserved_output_tokens += tokens;
        transaction.execute(
            "UPDATE broker_grants SET requests=requests+1, reserved_output_tokens=reserved_output_tokens+?2 WHERE id=?1",
            params![grant.parent_id.as_deref().unwrap_or(id), tokens],
        )?;
        if grant.parent_id.is_some() {
            transaction.execute(
                "UPDATE broker_online_delegations SET requests=?2,reserved_output_tokens=?3 WHERE id=?1",
                params![id, grant.requests, grant.reserved_output_tokens],
            )?;
        }
        transaction.commit()?;
        Ok(grant)
    }
}

fn valid_policy(policy: &Policy) -> bool {
    matches!(policy.provider.as_str(), "openai" | "anthropic")
        && !policy.credential.trim().is_empty()
        && !policy.credential.chars().any(char::is_control)
        && !policy.environment.is_empty()
        && (1..=86_400).contains(&policy.ttl_seconds)
        && (1..=10_000).contains(&policy.max_requests)
        && (1..=32_768).contains(&policy.max_output_tokens)
        && (1..=10_000_000).contains(&policy.total_output_tokens)
        && (1..=32).contains(&policy.models.len())
        && policy.models.iter().all(|model| {
            (1..=128).contains(&model.len())
                && model
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
        })
        && policy.models.iter().collect::<BTreeSet<_>>().len() == policy.models.len()
}

fn initialise_schema(connection: &Connection) -> Result<()> {
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS broker_grants (
            id TEXT PRIMARY KEY NOT NULL,
            project_id TEXT NOT NULL,
            project_root TEXT NOT NULL,
            provider TEXT NOT NULL,
            credential TEXT NOT NULL,
            environment TEXT NOT NULL,
            vault_binding TEXT NOT NULL,
            expires_at_ms INTEGER NOT NULL,
            revoked INTEGER NOT NULL DEFAULT 0,
            max_requests INTEGER NOT NULL,
            requests INTEGER NOT NULL DEFAULT 0,
            max_output_tokens INTEGER NOT NULL,
            total_output_tokens INTEGER NOT NULL,
            reserved_output_tokens INTEGER NOT NULL DEFAULT 0
        );
        CREATE TABLE IF NOT EXISTS broker_delegations (
            id TEXT PRIMARY KEY NOT NULL,
            parent_id TEXT NOT NULL REFERENCES broker_grants(id),
            request_id TEXT NOT NULL,
            model TEXT NOT NULL,
            expires_at_ms INTEGER NOT NULL,
            revoked INTEGER NOT NULL DEFAULT 0,
            max_requests INTEGER NOT NULL,
            requests INTEGER NOT NULL DEFAULT 0,
            max_output_tokens INTEGER NOT NULL,
            total_output_tokens INTEGER NOT NULL,
            reserved_output_tokens INTEGER NOT NULL DEFAULT 0
        );
        CREATE TABLE IF NOT EXISTS broker_online_delegations (
            id TEXT PRIMARY KEY NOT NULL,
            parent_id TEXT NOT NULL REFERENCES broker_grants(id),
            request_id TEXT NOT NULL,
            issuer TEXT NOT NULL, subject TEXT NOT NULL,
            organisation TEXT NOT NULL, environment TEXT NOT NULL,
            model TEXT NOT NULL,
            expires_at_ms INTEGER NOT NULL,
            revoked INTEGER NOT NULL DEFAULT 0,
            max_requests INTEGER NOT NULL,
            requests INTEGER NOT NULL DEFAULT 0,
            max_output_tokens INTEGER NOT NULL,
            total_output_tokens INTEGER NOT NULL,
            reserved_output_tokens INTEGER NOT NULL DEFAULT 0
        );
        CREATE INDEX IF NOT EXISTS broker_online_children ON broker_online_delegations(parent_id);
        CREATE INDEX IF NOT EXISTS broker_children ON broker_delegations(parent_id);
        CREATE TABLE IF NOT EXISTS broker_grant_models (
            grant_id TEXT NOT NULL REFERENCES broker_grants(id),
            position INTEGER NOT NULL,
            model TEXT NOT NULL,
            PRIMARY KEY (grant_id, position)
        );",
    )?;
    Ok(())
}

fn read_grant(row: &Row<'_>) -> rusqlite::Result<Grant> {
    Ok(Grant {
        parent_id: None,
        access_request_id: None,
        id: row.get(0)?,
        provider: row.get(1)?,
        credential: row.get(2)?,
        environment: row.get(3)?,
        models: Vec::new(),
        expires_at_ms: row.get(4)?,
        revoked: row.get(5)?,
        max_requests: row.get(6)?,
        requests: row.get(7)?,
        max_output_tokens: row.get(8)?,
        total_output_tokens: row.get(9)?,
        reserved_output_tokens: row.get(10)?,
        vault_binding: row.get(11)?,
    })
}

fn load_models(connection: &Connection, grant: &mut Grant) -> Result<()> {
    let mut statement = connection
        .prepare("SELECT model FROM broker_grant_models WHERE grant_id = ?1 ORDER BY position")?;
    grant.models = statement
        .query_map([&grant.id], |row| row.get(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(())
}

fn check_grant(
    connection: &Connection,
    project: &str,
    root: &str,
    id: &str,
    model: &str,
    tokens: u32,
) -> Result<Grant> {
    let mut grant = connection
        .query_row(
            &format!(
                "SELECT {GRANT_COLUMNS} FROM broker_grants
             WHERE project_id = ?1 AND project_root = ?2 AND id = COALESCE((SELECT parent_id FROM broker_online_delegations WHERE id=?3),?3)"
            ),
            params![project, root, id],
            read_grant,
        )
        .optional()?
        .ok_or_else(unavailable)?;
    load_models(connection, &mut grant)?;
    check_limits(&grant, model, tokens)?;
    let result = delegation::resolve(connection, grant, id)?;
    if result.parent_id.is_some() {
        check_limits(&result, model, tokens)?;
    }
    Ok(result)
}

fn check_limits(grant: &Grant, model: &str, tokens: u32) -> Result<()> {
    if grant.revoked
        || grant.expires_at_ms <= now_ms()?
        || grant.requests >= grant.max_requests
        || tokens == 0
        || tokens > grant.max_output_tokens
        || tokens
            > grant
                .total_output_tokens
                .saturating_sub(grant.reserved_output_tokens)
        || !grant.models.iter().any(|allowed| allowed == model)
    {
        return Err(unavailable());
    }
    Ok(())
}

fn unavailable() -> Error {
    Error::Input("broker grant is unavailable for this request".into())
}

fn now_ms() -> Result<i64> {
    let elapsed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| unavailable())?;
    i64::try_from(elapsed.as_millis()).map_err(|_| unavailable())
}

#[cfg(test)]
mod tests {
    use std::sync::Barrier;

    use super::*;

    fn policy() -> Policy {
        Policy {
            provider: "openai".into(),
            credential: "OPENAI_API_KEY".into(),
            environment: "dev".into(),
            vault_binding: "fixture".into(),
            models: vec!["model-v2".into(), "model-v1".into()],
            ttl_seconds: 60,
            max_requests: 3,
            max_output_tokens: 10,
            total_output_tokens: 15,
        }
    }

    #[test]
    fn validates_policy() {
        let directory = tempfile::tempdir().unwrap();
        let store = ApprovalStore::open(directory.path()).unwrap();
        for invalid in [
            Policy {
                provider: "other".into(),
                ..policy()
            },
            Policy {
                credential: "bad\nname".into(),
                ..policy()
            },
            Policy {
                models: vec!["model:1".into()],
                ..policy()
            },
            Policy {
                models: vec!["model-v2".into(); 2],
                ..policy()
            },
            Policy {
                models: vec!["a".repeat(129)],
                ..policy()
            },
            Policy {
                ttl_seconds: 86_401,
                ..policy()
            },
            Policy {
                max_requests: 0,
                ..policy()
            },
            Policy {
                max_output_tokens: 32_769,
                ..policy()
            },
            Policy {
                total_output_tokens: 10_000_001,
                ..policy()
            },
        ] {
            assert!(matches!(
                store.broker_create("project", "root", invalid),
                Err(Error::Input(_))
            ));
        }
        assert!(store.broker_list("project", "root").unwrap().is_empty());
    }

    #[test]
    fn enforces_scope_model_and_revocation() {
        let directory = tempfile::tempdir().unwrap();
        let store = ApprovalStore::open(directory.path()).unwrap();
        let grant = store.broker_create("project", "root", policy()).unwrap();
        let id = &grant.id;
        for (project, root, model) in [
            ("other", "root", "model-v1"),
            ("project", "other", "model-v1"),
            ("project", "root", "MODEL-V1"),
        ] {
            assert!(matches!(
                store.broker_check(project, root, id, model, 1),
                Err(Error::Input(_))
            ));
        }
        assert!(store.broker_list("other", "root").unwrap().is_empty());
        assert_eq!(
            store.broker_list("project", "root").unwrap()[0].models,
            grant.models
        );
        assert!(matches!(
            store.broker_revoke("project", Some("other"), id),
            Err(Error::Input(_))
        ));
        store
            .broker_check("project", "root", id, "model-v1", 1)
            .unwrap();
        assert!(store.broker_revoke("other", None, id).is_err());
        store.broker_revoke("project", Some("root"), id).unwrap();
        assert!(store.broker_list("project", "root").unwrap()[0].revoked);
        assert!(matches!(
            store.broker_claim("project", "root", id, "model-v1", 1),
            Err(Error::Input(_))
        ));
    }

    #[test]
    fn checks_and_reserves_output_allowance() {
        let directory = tempfile::tempdir().unwrap();
        let store = ApprovalStore::open(directory.path()).unwrap();
        let grant = store.broker_create("project", "root", policy()).unwrap();
        let id = &grant.id;
        assert_eq!(
            store
                .broker_check("project", "root", id, "model-v1", 10)
                .unwrap()
                .requests,
            0
        );
        for tokens in [0, 11] {
            assert!(matches!(
                store.broker_claim("project", "root", id, "model-v1", tokens),
                Err(Error::Input(_))
            ));
        }
        let first = store
            .broker_claim("project", "root", id, "model-v1", 10)
            .unwrap();
        assert_eq!((first.requests, first.reserved_output_tokens), (1, 10));
        assert!(matches!(
            store.broker_claim("project", "root", id, "model-v2", 6),
            Err(Error::Input(_))
        ));
        let second = store
            .broker_claim("project", "root", id, "model-v2", 5)
            .unwrap();
        assert_eq!((second.requests, second.reserved_output_tokens), (2, 15));
        assert!(matches!(
            store.broker_check("project", "root", id, "model-v1", 1),
            Err(Error::Input(_))
        ));
    }

    #[test]
    fn expired_grant_cannot_be_claimed() {
        let directory = tempfile::tempdir().unwrap();
        let store = ApprovalStore::open(directory.path()).unwrap();
        let grant = store.broker_create("project", "root", policy()).unwrap();
        store
            .connection
            .execute(
                "UPDATE broker_grants SET expires_at_ms = 0 WHERE id = ?1",
                [&grant.id],
            )
            .unwrap();
        assert!(matches!(
            store.broker_claim("project", "root", &grant.id, "model-v1", 1),
            Err(Error::Input(_))
        ));
        assert_eq!(store.broker_list("project", "root").unwrap()[0].requests, 0);
    }

    #[test]
    fn concurrent_claims_cannot_share_the_last_request() {
        let directory = tempfile::tempdir().unwrap();
        let store = ApprovalStore::open(directory.path()).unwrap();
        let grant = store
            .broker_create(
                "project",
                "root",
                Policy {
                    max_requests: 1,
                    ..policy()
                },
            )
            .unwrap();
        let first_store = ApprovalStore::open(directory.path()).unwrap();
        let second_store = ApprovalStore::open(directory.path()).unwrap();
        let barrier = Barrier::new(2);
        let results = std::thread::scope(|scope| {
            let claim = |store: ApprovalStore| {
                barrier.wait();
                store.broker_claim("project", "root", &grant.id, "model-v1", 2)
            };
            let first = scope.spawn(move || claim(first_store));
            let second = scope.spawn(move || claim(second_store));
            [first.join().unwrap(), second.join().unwrap()]
        });
        assert!(matches!(
            results,
            [Ok(_), Err(Error::Input(_))] | [Err(Error::Input(_)), Ok(_)]
        ));
        let grants = store.broker_list("project", "root").unwrap();
        assert_eq!(
            (grants[0].requests, grants[0].reserved_output_tokens),
            (1, 2)
        );
    }
}
