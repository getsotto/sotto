use rusqlite::{params, Transaction, TransactionBehavior};

use super::{initialise_schema, now_ms, unavailable};
use crate::agent_approvals::ApprovalStore;
use crate::error::{Error, Result};

impl ApprovalStore {
    pub fn broker_tighten(
        &self,
        project: &str,
        root: &str,
        id: &str,
        max_requests: Option<u32>,
        total_output_tokens: Option<u32>,
    ) -> Result<()> {
        if (max_requests.is_none() && total_output_tokens.is_none())
            || max_requests == Some(0)
            || total_output_tokens == Some(0)
        {
            return Err(Error::Input(
                "provide at least one positive broker budget limit".into(),
            ));
        }

        let transaction =
            Transaction::new_unchecked(&self.connection, TransactionBehavior::Immediate)?;
        initialise_schema(&transaction)?;
        let changed = transaction.execute(
            "UPDATE broker_grants
             SET max_requests = COALESCE(?4, max_requests),
                 total_output_tokens = COALESCE(?5, total_output_tokens)
             WHERE project_id = ?1 AND project_root = ?2 AND id = ?3
               AND revoked = 0 AND expires_at_ms > ?6
               AND (?4 IS NULL OR ?4 BETWEEN requests AND max_requests)
               AND (?5 IS NULL OR ?5 BETWEEN reserved_output_tokens AND total_output_tokens)
               AND (?4 < max_requests OR ?5 < total_output_tokens)",
            params![
                project,
                root,
                id,
                max_requests,
                total_output_tokens,
                now_ms()?
            ],
        )?;
        if changed == 0 {
            return Err(unavailable());
        }
        transaction.commit()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Barrier;

    use super::*;
    use crate::broker_grants::{AccessBinding, Delegation, Grant, Policy};
    use uuid::Uuid;

    fn create(store: &ApprovalStore, project: &str, root: &str) -> Grant {
        store
            .broker_create(
                project,
                root,
                Policy {
                    provider: "openai".into(),
                    credential: "fixture".into(),
                    environment: "dev".into(),
                    vault_binding: "fixture".into(),
                    models: vec!["model".into()],
                    ttl_seconds: 3600,
                    max_requests: 4,
                    max_output_tokens: 8,
                    total_output_tokens: 16,
                },
            )
            .unwrap()
    }

    fn setup() -> (tempfile::TempDir, ApprovalStore, Grant) {
        let directory = tempfile::tempdir().unwrap();
        let store = ApprovalStore::open(directory.path()).unwrap();
        let grant = create(&store, "project", "root");
        (directory, store, grant)
    }

    fn budgets(grant: &Grant) -> (u32, u32, u32, u32) {
        (
            grant.max_requests,
            grant.total_output_tokens,
            grant.requests,
            grant.reserved_output_tokens,
        )
    }

    #[test]
    fn rejects_invalid_updates_atomically() {
        let (_directory, store, grant) = setup();
        for _ in 0..2 {
            store
                .broker_claim("project", "root", &grant.id, "model", 4)
                .unwrap();
        }
        for (requests, tokens) in [
            (None, None),
            (Some(4), Some(16)),
            (Some(0), Some(12)),
            (Some(3), Some(0)),
            (Some(5), Some(12)),
            (Some(3), Some(17)),
            (Some(1), Some(12)),
            (Some(3), Some(7)),
        ] {
            assert!(matches!(
                store.broker_tighten("project", "root", &grant.id, requests, tokens),
                Err(Error::Input(_))
            ));
            assert_eq!(
                budgets(&store.broker_list("project", "root").unwrap()[0]),
                (4, 16, 2, 8)
            );
        }
    }

    #[test]
    fn scopes_updates_and_rejects_unavailable_grants() {
        let (_directory, store, grant) = setup();
        let other_project = create(&store, "other", "root");
        let other_root = create(&store, "project", "other");
        for (project, root, id) in [
            ("project", "other", grant.id.as_str()),
            ("other", "root", grant.id.as_str()),
            ("project", "root", "missing"),
        ] {
            assert!(store
                .broker_tighten(project, root, id, Some(2), None)
                .is_err());
        }
        store
            .broker_tighten("project", "root", &grant.id, Some(2), None)
            .unwrap();
        store
            .broker_revoke("project", Some("root"), &grant.id)
            .unwrap();
        assert!(store
            .broker_tighten("project", "root", &grant.id, Some(1), None)
            .is_err());
        store
            .connection
            .execute(
                "UPDATE broker_grants SET revoked = 0, expires_at_ms = 0 WHERE id = ?1",
                [&grant.id],
            )
            .unwrap();
        assert!(store
            .broker_tighten("project", "root", &grant.id, Some(1), None)
            .is_err());
        for (project, root, expected) in [
            ("project", "root", 2),
            ("other", "root", other_project.max_requests),
            ("project", "other", other_root.max_requests),
        ] {
            assert_eq!(
                budgets(&store.broker_list(project, root).unwrap()[0]),
                (expected, 16, 0, 0)
            );
        }
    }

    #[test]
    fn persists_limits_at_current_consumption() {
        let (directory, store, grant) = setup();
        store
            .broker_claim("project", "root", &grant.id, "model", 4)
            .unwrap();
        store
            .broker_tighten("project", "root", &grant.id, None, Some(4))
            .unwrap();
        assert!(store
            .broker_claim("project", "root", &grant.id, "model", 1)
            .is_err());
        store
            .broker_tighten("project", "root", &grant.id, Some(1), None)
            .unwrap();
        drop(store);
        let reopened = ApprovalStore::open(directory.path()).unwrap();
        assert_eq!(
            budgets(&reopened.broker_list("project", "root").unwrap()[0]),
            (1, 4, 1, 4)
        );
    }

    #[test]
    fn delegates_share_the_tightened_root_budget() {
        let (_directory, store, grant) = setup();
        let delegate = || {
            store
                .broker_delegate(
                    "project",
                    "root",
                    &grant.id,
                    Delegation {
                        access: AccessBinding::fixture(),
                        request_id: Uuid::new_v4(),
                        model: "model".into(),
                        ttl_seconds: 300,
                        max_requests: 3,
                        max_output_tokens: 8,
                        total_output_tokens: 12,
                    },
                )
                .unwrap()
        };
        let first = delegate();
        let second = delegate();
        store
            .broker_claim("project", "root", &first.id, "model", 4)
            .unwrap();
        assert!(store
            .broker_tighten("project", "root", &first.id, Some(1), None)
            .is_err());
        store
            .broker_tighten("project", "root", &grant.id, Some(2), Some(6))
            .unwrap();
        assert!(store
            .broker_claim("project", "root", &second.id, "model", 3)
            .is_err());
        store
            .broker_claim("project", "root", &second.id, "model", 1)
            .unwrap();
        for id in [&grant.id, &first.id, &second.id] {
            assert!(store
                .broker_claim("project", "root", id, "model", 1)
                .is_err());
        }
        let listed = store.broker_list("project", "root").unwrap();
        let child = |id: &str| listed.iter().find(|grant| grant.id == id).unwrap();
        assert_eq!(budgets(child(&first.id)), (3, 12, 1, 4));
        assert_eq!(budgets(child(&second.id)), (3, 12, 1, 1));
    }

    #[test]
    fn tightening_serialises_with_concurrent_claims() {
        let (directory, store, grant) = setup();
        let writer = ApprovalStore::open(directory.path()).unwrap();
        let first = ApprovalStore::open(directory.path()).unwrap();
        let second = ApprovalStore::open(directory.path()).unwrap();
        let barrier = Barrier::new(3);
        let (tighten, claims) = std::thread::scope(|scope| {
            let claim = |connection: ApprovalStore| {
                barrier.wait();
                connection.broker_claim("project", "root", &grant.id, "model", 4)
            };
            let first = scope.spawn(move || claim(first));
            let second = scope.spawn(move || claim(second));
            let start = &barrier;
            let id = &grant.id;
            let tighten = scope.spawn(move || {
                start.wait();
                writer.broker_tighten("project", "root", id, Some(1), Some(4))
            });
            (
                tighten.join().unwrap(),
                [first.join().unwrap(), second.join().unwrap()],
            )
        });
        let saved = store.broker_list("project", "root").unwrap();
        match tighten {
            Ok(()) => {
                assert_eq!(claims.iter().filter(|result| result.is_ok()).count(), 1);
                assert!(claims
                    .iter()
                    .any(|result| matches!(result, Err(Error::Input(_)))));
                assert_eq!(budgets(&saved[0]), (1, 4, 1, 4));
            }
            Err(Error::Input(_)) => {
                assert!(claims.iter().all(Result::is_ok));
                assert_eq!(budgets(&saved[0]), (4, 16, 2, 8));
            }
            Err(error) => panic!("unexpected tightening error: {error}"),
        }
    }
}
