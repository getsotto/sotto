use super::*;
use std::collections::BTreeMap;

const PROJECT: &str = "project";
const ROOT: &str = "/checkout";
const ENVIRONMENT: &str = "dev";
const FINGERPRINT: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

fn spec(name: &str, max_runs: u32) -> NewSession {
    NewSession {
        name: name.into(),
        environment: ENVIRONMENT.into(),
        tasks: BTreeMap::from([("build".into(), FINGERPRINT.into())]),
        ttl_seconds: 600,
        max_runs,
    }
}

fn create_in(store: &ApprovalStore, project: &str, root: &str, name: &str) -> AgentSession {
    store.create_session(project, root, spec(name, 4)).unwrap()
}

fn setup(max_runs: u32) -> (tempfile::TempDir, ApprovalStore, AgentSession) {
    let directory = tempfile::tempdir().unwrap();
    let store = ApprovalStore::open(directory.path()).unwrap();
    let parent = store
        .create_session(PROJECT, ROOT, spec("parent", max_runs))
        .unwrap();
    (directory, store, parent)
}

#[test]
fn audit_orders_events_and_filters_exact_scopes_before_the_limit() {
    let (_directory, store, parent) = setup(4);
    create_in(&store, "other-project", ROOT, "other-project");
    create_in(&store, PROJECT, "/other-checkout", "other-root");
    let worker = store
        .delegate_sessions(PROJECT, ROOT, &parent.id, vec![spec("worker", 2)])
        .unwrap()
        .remove(0);
    assert!(store
        .claim_session(
            PROJECT,
            ROOT,
            &worker.id,
            ENVIRONMENT,
            "build",
            FINGERPRINT,
            || Ok(true)
        )
        .unwrap());

    let events = store.session_audit(PROJECT, ROOT, None, 100).unwrap();
    assert_eq!(
        events
            .iter()
            .map(|event| event.kind.as_str())
            .collect::<Vec<_>>(),
        ["claimed", "delegated", "created"]
    );
    assert_eq!(events[0].session_id, worker.id);
    assert_eq!(events[0].parent_id.as_deref(), Some(parent.id.as_str()));
    assert_eq!(events[0].task.as_deref(), Some("build"));

    let exact_parent = store
        .session_audit(PROJECT, ROOT, Some(&parent.id), 1)
        .unwrap();
    assert_eq!(exact_parent.len(), 1);
    assert_eq!(exact_parent[0].kind, "created");
}

#[test]
fn audit_claim_and_delegation_events_roll_back_with_their_transactions() {
    let (_directory, store, parent) = setup(4);
    store
        .approve(PROJECT, ROOT, "build", ENVIRONMENT, FINGERPRINT)
        .unwrap();
    let grant = store
        .matching_grant(PROJECT, ROOT, "build", ENVIRONMENT, FINGERPRINT)
        .unwrap()
        .unwrap();

    let mut invalid = spec("invalid", 1);
    invalid.tasks = BTreeMap::from([("not-approved".into(), FINGERPRINT.into())]);
    assert!(store
        .delegate_sessions(
            PROJECT,
            ROOT,
            &parent.id,
            vec![spec("rolled-back", 1), invalid]
        )
        .is_err());
    assert_eq!(
        store.session_audit(PROJECT, ROOT, None, 100).unwrap().len(),
        1
    );

    let worker = store
        .delegate_sessions(PROJECT, ROOT, &parent.id, vec![spec("worker", 2)])
        .unwrap()
        .remove(0);
    for outcome in [
        Ok(false),
        Err(crate::error::Error::Input("test error".into())),
        Ok(true),
    ] {
        let expected = outcome.as_ref().ok().copied();
        let committed = expected == Some(true);
        let result = store.claim_session(
            PROJECT,
            ROOT,
            &worker.id,
            ENVIRONMENT,
            "build",
            FINGERPRINT,
            || {
                assert!(store.consume(PROJECT, ROOT, "build", ENVIRONMENT, FINGERPRINT, grant)?);
                outcome
            },
        );
        match expected {
            Some(expected) => assert_eq!(result.ok(), Some(expected)),
            None => assert!(matches!(result, Err(crate::error::Error::Input(_)))),
        }
        assert_eq!(
            store
                .matching_grant(PROJECT, ROOT, "build", ENVIRONMENT, FINGERPRINT)
                .unwrap(),
            (!committed).then_some(grant)
        );

        let events = store.session_audit(PROJECT, ROOT, None, 100).unwrap();
        assert_eq!(events.len(), 2 + usize::from(committed));
        assert_eq!(
            events
                .iter()
                .filter(|event| event.kind == "claimed")
                .count(),
            usize::from(committed)
        );
    }
}

#[test]
fn audit_records_only_one_direct_revocation_per_session() {
    let (_directory, store, parent) = setup(4);
    let worker = store
        .delegate_sessions(PROJECT, ROOT, &parent.id, vec![spec("worker", 2)])
        .unwrap()
        .remove(0);

    for _ in 0..2 {
        store.revoke_session(PROJECT, ROOT, &parent.id).unwrap();
    }
    let indirectly_revoked = store
        .session_audit(PROJECT, ROOT, Some(&worker.id), 100)
        .unwrap();
    assert_eq!(
        indirectly_revoked
            .iter()
            .map(|event| event.kind.as_str())
            .collect::<Vec<_>>(),
        ["delegated"]
    );

    for _ in 0..2 {
        store.revoke_session(PROJECT, ROOT, &worker.id).unwrap();
    }
    let events = store.session_audit(PROJECT, ROOT, None, 100).unwrap();
    assert_eq!(
        events
            .iter()
            .filter(|event| event.kind == "revoked")
            .count(),
        2
    );
    for id in [&parent.id, &worker.id] {
        assert_eq!(
            events
                .iter()
                .filter(|event| event.kind == "revoked" && event.session_id == *id)
                .count(),
            1
        );
    }
}

#[test]
fn journal_rollback_cannot_undo_worker_or_parent_revocation() {
    let (directory, store, parent) = setup(4);
    let worker = store
        .delegate_sessions(PROJECT, ROOT, &parent.id, vec![spec("worker", 2)])
        .unwrap()
        .remove(0);
    store
        .connection
        .execute_batch(
            "CREATE TRIGGER rollback_event BEFORE INSERT ON agent_session_events
         BEGIN SELECT RAISE(ROLLBACK, 'fixture'); END;",
        )
        .unwrap();
    for id in [&worker.id, &parent.id] {
        store.revoke_session(PROJECT, ROOT, id).unwrap();
        let reopened = ApprovalStore::open(directory.path()).unwrap();
        assert!(reopened.inspect_session(PROJECT, ROOT, id).unwrap().revoked);
    }
    assert_eq!(
        store.session_audit(PROJECT, ROOT, None, 10).unwrap().len(),
        2
    );
}

#[test]
fn audit_retains_the_last_1000_events_across_the_approvals_database() {
    let (_directory, store, _oldest) = setup(4);
    let current = create_in(&store, "other-project", "/other-checkout", "current");
    let before = store
        .session_audit("other-project", "/other-checkout", None, 1)
        .unwrap()[0]
        .id;
    store
        .connection
        .execute(
            "WITH RECURSIVE seq(n) AS (VALUES(1) UNION ALL SELECT n+1 FROM seq WHERE n<999)
         INSERT INTO agent_session_events(at_ms, kind, session_id, task)
         SELECT n, 'claimed', ?1, 'build' FROM seq",
            [&current.id],
        )
        .unwrap();
    store
        .revoke_session("other-project", "/other-checkout", &current.id)
        .unwrap();

    assert!(store
        .session_audit(PROJECT, ROOT, None, 1000)
        .unwrap()
        .is_empty());
    let retained = store
        .session_audit("other-project", "/other-checkout", None, 1000)
        .unwrap();
    assert_eq!(retained.len(), 1000);
    assert_eq!(retained[0].kind, "revoked");
    assert!(retained.windows(2).all(|pair| pair[0].id > pair[1].id));
    assert_eq!(retained.last().unwrap().id, before + 1);
}
