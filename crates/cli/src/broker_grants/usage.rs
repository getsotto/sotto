use std::ops::AddAssign;

use rusqlite::{params, Transaction, TransactionBehavior};
use serde::Serialize;

use super::now_ms;
use crate::agent_approvals::ApprovalStore;
use crate::error::Result;

#[derive(Debug, Default, PartialEq, Eq, Serialize)]
pub struct Metrics {
    pub grants: u64,
    pub requests: u64,
    pub reserved_output_tokens: u64,
    pub delegated_requests: u64,
    pub delegated_reserved_output_tokens: u64,
    pub remaining_requests: u64,
    pub remaining_output_tokens: u64,
}

impl AddAssign<&Metrics> for Metrics {
    fn add_assign(&mut self, other: &Metrics) {
        self.grants += other.grants;
        self.requests += other.requests;
        self.reserved_output_tokens += other.reserved_output_tokens;
        self.delegated_requests += other.delegated_requests;
        self.delegated_reserved_output_tokens += other.delegated_reserved_output_tokens;
        self.remaining_requests += other.remaining_requests;
        self.remaining_output_tokens += other.remaining_output_tokens;
    }
}

#[derive(Debug, Serialize)]
pub struct ProviderUsage {
    pub provider: String,
    #[serde(flatten)]
    pub metrics: Metrics,
}

#[derive(Debug, Serialize)]
pub struct UsageReport {
    pub version: u32,
    pub totals: Metrics,
    pub providers: Vec<ProviderUsage>,
}

impl ApprovalStore {
    pub fn broker_usage(&self, project: &str, root: &str) -> Result<UsageReport> {
        let transaction =
            Transaction::new_unchecked(&self.connection, TransactionBehavior::Deferred)?;
        let mut report = UsageReport {
            version: 1,
            totals: Metrics::default(),
            providers: Vec::new(),
        };
        let table_exists = |name| {
            transaction.query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = ?1)",
                [name],
                |row| row.get::<_, bool>(0),
            )
        };

        if table_exists("broker_grants")? {
            // Older stores may lack one or both delegation tables.
            let mut children = String::from(
                "SELECT NULL AS parent_id, 0 AS requests, 0 AS reserved_output_tokens WHERE 0",
            );
            for table in ["broker_delegations", "broker_online_delegations"] {
                if table_exists(table)? {
                    children.push_str(&format!(
                        " UNION ALL SELECT child.parent_id, child.requests, child.reserved_output_tokens
                          FROM scoped JOIN {table} AS child ON child.parent_id = scoped.id"
                    ));
                }
            }

            let mut statement = transaction.prepare(&format!(
                "WITH scoped AS (
                    SELECT id, provider, requests, reserved_output_tokens,
                           max_requests - requests AS request_capacity,
                           total_output_tokens - reserved_output_tokens AS output_capacity,
                           revoked = 0 AND expires_at_ms > ?3 AND requests < max_requests
                               AND reserved_output_tokens < total_output_tokens AS usable
                    FROM broker_grants WHERE project_id = ?1 AND project_root = ?2
                ), children AS ({children}), delegated AS (
                    SELECT parent_id, SUM(requests) AS requests,
                           SUM(reserved_output_tokens) AS reserved_output_tokens
                    FROM children GROUP BY parent_id
                )
                SELECT provider, COUNT(*), SUM(scoped.requests), SUM(scoped.reserved_output_tokens),
                       COALESCE(SUM(delegated.requests), 0),
                       COALESCE(SUM(delegated.reserved_output_tokens), 0),
                       SUM(CASE WHEN usable THEN request_capacity ELSE 0 END),
                       SUM(CASE WHEN usable THEN output_capacity ELSE 0 END)
                FROM scoped LEFT JOIN delegated ON delegated.parent_id = scoped.id
                GROUP BY provider ORDER BY provider COLLATE BINARY"
            ))?;
            let providers = statement.query_map(params![project, root, now_ms()?], |row| {
                let counter = |index| {
                    let value = row.get::<_, i64>(index)?;
                    u64::try_from(value)
                        .map_err(|_| rusqlite::Error::IntegralValueOutOfRange(index, value))
                };
                Ok(ProviderUsage {
                    provider: row.get(0)?,
                    metrics: Metrics {
                        grants: counter(1)?,
                        requests: counter(2)?,
                        reserved_output_tokens: counter(3)?,
                        delegated_requests: counter(4)?,
                        delegated_reserved_output_tokens: counter(5)?,
                        remaining_requests: counter(6)?,
                        remaining_output_tokens: counter(7)?,
                    },
                })
            })?;
            for provider in providers {
                let provider = provider?;
                report.totals += &provider.metrics;
                report.providers.push(provider);
            }
        }

        transaction.commit()?;
        Ok(report)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::broker_grants::Policy;

    #[test]
    fn empty_report_does_not_create_broker_tables() {
        let directory = tempfile::tempdir().unwrap();
        let store = ApprovalStore::open(directory.path()).unwrap();
        store
            .connection
            .execute_batch("PRAGMA query_only = ON")
            .unwrap();

        let report = store.broker_usage("project", "/checkout").unwrap();
        assert_eq!(report.version, 1);
        assert_eq!(report.totals, Metrics::default());
        assert!(report.providers.is_empty());
    }

    #[test]
    fn reservations_across_grants_can_exceed_a_32_bit_counter() {
        let directory = tempfile::tempdir().unwrap();
        let store = ApprovalStore::open(directory.path()).unwrap();
        super::super::initialise_schema(&store.connection).unwrap();
        store
            .connection
            .execute_batch(
                "WITH RECURSIVE ids(n) AS (VALUES(1) UNION ALL SELECT n+1 FROM ids WHERE n<430)
             INSERT INTO broker_grants
             (id, project_id, project_root, provider, credential, environment, vault_binding,
              expires_at_ms, max_requests, requests, max_output_tokens, total_output_tokens,
              reserved_output_tokens)
             SELECT n, 'project', '/checkout', 'openai', 'fixture', 'dev', 'fixture',
                    0, 1000, 1000, 10000, 10000000, 10000000 FROM ids",
            )
            .unwrap();
        let report = store.broker_usage("project", "/checkout").unwrap();
        assert_eq!(report.totals.reserved_output_tokens, 4_300_000_000);
        assert_eq!(report.providers[0].metrics, report.totals);
    }

    #[test]
    fn reports_scoped_history_and_available_capacity_without_private_fields() {
        let directory = tempfile::tempdir().unwrap();
        let store = ApprovalStore::open(directory.path()).unwrap();
        let create = |project, root, provider: &str| {
            store
                .broker_create(
                    project,
                    root,
                    Policy {
                        provider: provider.into(),
                        credential: "private-credential".into(),
                        environment: "private-environment".into(),
                        vault_binding: "private-binding".into(),
                        models: vec!["private-model".into()],
                        ttl_seconds: 3600,
                        max_requests: 5,
                        max_output_tokens: 10,
                        total_output_tokens: 20,
                    },
                )
                .unwrap()
        };
        let parent = create("project", "/checkout", "openai");
        let expired = create("project", "/checkout", "openai");
        let revoked = create("project", "/checkout", "openai");
        let requests_exhausted = create("project", "/checkout", "openai");
        let tokens_exhausted = create("project", "/checkout", "openai");
        create("project", "/checkout", "anthropic");
        create("project", "/other", "openai");
        create("other", "/checkout", "openai");

        for (grant, requests, tokens) in [
            (&parent, 3, 9),
            (&expired, 1, 2),
            (&revoked, 1, 3),
            (&requests_exhausted, 5, 6),
            (&tokens_exhausted, 2, 20),
        ] {
            store.connection.execute(
                "UPDATE broker_grants SET requests = ?2, reserved_output_tokens = ?3 WHERE id = ?1",
                params![grant.id, requests, tokens],
            ).unwrap();
        }
        store
            .connection
            .execute(
                "UPDATE broker_grants SET expires_at_ms = 0 WHERE id = ?1",
                [&expired.id],
            )
            .unwrap();
        store
            .broker_revoke("project", Some("/checkout"), &revoked.id)
            .unwrap();

        store
            .connection
            .execute(
                "INSERT INTO broker_delegations VALUES
             ('legacy-id', ?1, 'request-id', 'private-model', 0, 1, 2, 1, 10, 10, 2)",
                [&parent.id],
            )
            .unwrap();
        store
            .connection
            .execute(
                "INSERT INTO broker_online_delegations VALUES
             ('online-id', ?1, 'request-id', 'issuer', 'subject', 'organisation',
              'private-environment', 'private-model', 0, 0, 2, 1, 10, 10, 3)",
                [&parent.id],
            )
            .unwrap();

        assert_eq!(
            serde_json::to_value(store.broker_usage("project", "/checkout").unwrap()).unwrap(),
            json!({
                "version": 1,
                "totals": {
                    "grants": 6, "requests": 12, "reserved_output_tokens": 40,
                    "delegated_requests": 2, "delegated_reserved_output_tokens": 5,
                    "remaining_requests": 7, "remaining_output_tokens": 31
                },
                "providers": [
                    {
                        "provider": "anthropic", "grants": 1, "requests": 0, "reserved_output_tokens": 0,
                        "delegated_requests": 0, "delegated_reserved_output_tokens": 0,
                        "remaining_requests": 5, "remaining_output_tokens": 20
                    },
                    {
                        "provider": "openai", "grants": 5, "requests": 12, "reserved_output_tokens": 40,
                        "delegated_requests": 2, "delegated_reserved_output_tokens": 5,
                        "remaining_requests": 2, "remaining_output_tokens": 11
                    }
                ]
            })
        );
    }
}
