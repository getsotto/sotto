use super::*;

fn policy() -> Policy {
    Policy {
        provider: "openai".into(),
        credential: "OPENAI_API_KEY".into(),
        environment: "dev".into(),
        vault_binding: "synthetic-binding".into(),
        models: vec!["model-v1".into(), "model-v2".into()],
        ttl_seconds: 3600,
        max_requests: 4,
        max_output_tokens: 8,
        total_output_tokens: 16,
    }
}

fn setup() -> (tempfile::TempDir, ApprovalStore, Grant) {
    let directory = tempfile::tempdir().unwrap();
    let store = ApprovalStore::open(directory.path()).unwrap();
    let parent = store.broker_create("project", "root", policy()).unwrap();
    (directory, store, parent)
}

fn delegation(
    model: &str,
    max_requests: u32,
    max_output_tokens: u32,
    total_output_tokens: u32,
) -> Delegation {
    Delegation {
        access: AccessBinding::fixture(),
        request_id: Uuid::new_v4(),
        model: model.into(),
        ttl_seconds: 300,
        max_requests,
        max_output_tokens,
        total_output_tokens,
    }
}

#[test]
fn delegates_scoped_child_with_request_metadata() {
    let (_directory, store, parent) = setup();
    let request_id = Uuid::new_v4();
    let child = store
        .broker_delegate(
            "project",
            "root",
            &parent.id,
            Delegation {
                request_id,
                ..delegation("model-v1", 2, 4, 6)
            },
        )
        .unwrap();

    assert_eq!(child.parent_id.as_deref(), Some(parent.id.as_str()));
    assert_eq!(
        child.access_request_id.as_deref(),
        Some(request_id.to_string().as_str())
    );
    assert_eq!(child.models, ["model-v1"]);
    assert_eq!(
        (
            child.max_requests,
            child.max_output_tokens,
            child.total_output_tokens
        ),
        (2, 4, 6)
    );
    assert_eq!(child.credential, parent.credential);
    let listed = store.broker_list("project", "root").unwrap();
    let listed_child = listed.iter().find(|grant| grant.id == child.id).unwrap();
    assert_eq!(listed_child.parent_id, Some(parent.id));
    assert_eq!(listed_child.access_request_id, Some(request_id.to_string()));
}

#[test]
fn rejects_escalation_and_chained_delegation() {
    let (_directory, store, parent) = setup();
    for limits in [
        delegation("model-outside-parent", 1, 1, 1),
        delegation("model-v1", 5, 1, 1),
        delegation("model-v1", 1, 9, 9),
        delegation("model-v1", 1, 1, 17),
        Delegation {
            ttl_seconds: 3601,
            ..delegation("model-v1", 1, 1, 1)
        },
    ] {
        assert!(store
            .broker_delegate("project", "root", &parent.id, limits)
            .is_err());
    }
    let child = store
        .broker_delegate(
            "project",
            "root",
            &parent.id,
            delegation("model-v1", 1, 2, 2),
        )
        .unwrap();
    assert!(store
        .broker_delegate(
            "project",
            "root",
            &child.id,
            delegation("model-v1", 1, 1, 1)
        )
        .is_err());
    assert!(store
        .broker_claim("project", "root", &child.id, "model-v2", 1)
        .is_err());
}

#[test]
fn siblings_share_parent_request_and_token_budget() {
    let (_directory, store, parent) = setup();
    let first = store
        .broker_delegate(
            "project",
            "root",
            &parent.id,
            delegation("model-v1", 1, 8, 8),
        )
        .unwrap();
    let second = store
        .broker_delegate(
            "project",
            "root",
            &parent.id,
            delegation("model-v2", 1, 8, 8),
        )
        .unwrap();

    store
        .broker_claim("project", "root", &parent.id, "model-v1", 8)
        .unwrap();
    store
        .broker_claim("project", "root", &first.id, "model-v1", 6)
        .unwrap();
    assert!(store
        .broker_claim("project", "root", &second.id, "model-v2", 3)
        .is_err());
    store
        .broker_claim("project", "root", &second.id, "model-v2", 2)
        .unwrap();
    assert!(store
        .broker_check("project", "root", &parent.id, "model-v1", 1)
        .is_err());
    let listed = store.broker_list("project", "root").unwrap();
    let listed_parent = listed.iter().find(|grant| grant.id == parent.id).unwrap();
    assert_eq!(
        (listed_parent.requests, listed_parent.reserved_output_tokens),
        (3, 16)
    );
}

#[test]
fn child_revoke_is_independent_and_parent_revoke_stops_children() {
    let (_directory, store, parent) = setup();
    let first = store
        .broker_delegate(
            "project",
            "root",
            &parent.id,
            delegation("model-v1", 2, 4, 6),
        )
        .unwrap();
    let second = store
        .broker_delegate(
            "project",
            "root",
            &parent.id,
            delegation("model-v2", 2, 4, 6),
        )
        .unwrap();

    store
        .broker_revoke("project", Some("root"), &first.id)
        .unwrap();
    assert!(store
        .broker_claim("project", "root", &first.id, "model-v1", 1)
        .is_err());
    store
        .broker_claim("project", "root", &second.id, "model-v2", 1)
        .unwrap();
    store
        .broker_revoke("project", Some("root"), &parent.id)
        .unwrap();
    assert!(store
        .broker_claim("project", "root", &second.id, "model-v2", 1)
        .is_err());
}

#[test]
fn concurrent_child_claims_cannot_share_last_parent_slot() {
    use std::sync::{Arc, Barrier};

    let (directory, store, parent) = setup();
    let first = store
        .broker_delegate(
            "project",
            "root",
            &parent.id,
            delegation("model-v1", 1, 2, 2),
        )
        .unwrap();
    let second = store
        .broker_delegate(
            "project",
            "root",
            &parent.id,
            delegation("model-v2", 1, 2, 2),
        )
        .unwrap();
    store
        .connection
        .execute(
            "UPDATE broker_grants SET max_requests=1 WHERE id=?1",
            [&parent.id],
        )
        .unwrap();
    let first_store = ApprovalStore::open(directory.path()).unwrap();
    let second_store = ApprovalStore::open(directory.path()).unwrap();
    let barrier = Arc::new(Barrier::new(2));
    let results = std::thread::scope(|scope| {
        let run =
            |store: ApprovalStore, barrier: Arc<Barrier>, child: Grant, model: &'static str| {
                barrier.wait();
                store.broker_claim("project", "root", &child.id, model, 1)
            };
        let first_barrier = Arc::clone(&barrier);
        let first = scope.spawn(move || run(first_store, first_barrier, first, "model-v1"));
        let second = scope.spawn(move || run(second_store, barrier, second, "model-v2"));
        [first.join().unwrap(), second.join().unwrap()]
    });
    assert!(matches!(results, [Ok(_), Err(_)] | [Err(_), Ok(_)]));
    let children = store.broker_list("project", "root").unwrap();
    let charged_children: Vec<_> = children
        .iter()
        .filter(|grant| grant.parent_id.is_some() && grant.requests == 1)
        .collect();
    assert_eq!(charged_children.len(), 1);
    let charged = store
        .broker_list("project", "root")
        .unwrap()
        .into_iter()
        .find(|grant| grant.parent_id.is_none())
        .unwrap();
    assert_eq!((charged.requests, charged.reserved_output_tokens), (1, 1));
}

#[test]
fn committed_child_and_parent_debits_survive_reopen_after_lost_reply() {
    let directory = tempfile::tempdir().unwrap();
    let store = ApprovalStore::open(directory.path()).unwrap();
    let parent = store.broker_create("project", "root", policy()).unwrap();
    let request_id = Uuid::new_v4();
    let child = store
        .broker_delegate(
            "project",
            "root",
            &parent.id,
            Delegation {
                request_id,
                ..delegation("model-v1", 2, 4, 6)
            },
        )
        .unwrap();

    // The debit commits before its reply reaches the caller; discard it to simulate a lost reply.
    drop(
        store
            .broker_claim("project", "root", &child.id, "model-v1", 3)
            .unwrap(),
    );
    drop(store);

    let reopened = ApprovalStore::open(directory.path()).unwrap();
    let listed = reopened.broker_list("project", "root").unwrap();
    let stored_parent = listed
        .iter()
        .find(|grant| grant.id == parent.id && grant.parent_id.is_none())
        .unwrap();
    let stored_child = listed.iter().find(|grant| grant.id == child.id).unwrap();

    assert_eq!(
        (stored_parent.requests, stored_parent.reserved_output_tokens),
        (1, 3)
    );
    assert_eq!(
        (stored_child.requests, stored_child.reserved_output_tokens),
        (1, 3)
    );
    assert_eq!(stored_child.parent_id.as_deref(), Some(parent.id.as_str()));
    let request_id = request_id.to_string();
    assert_eq!(
        stored_child.access_request_id.as_deref(),
        Some(request_id.as_str())
    );
    assert_eq!(stored_child.models, ["model-v1"]);
    assert_eq!(
        reopened
            .broker_check("project", "root", &child.id, "model-v1", 1)
            .unwrap()
            .id,
        child.id
    );
    assert!(reopened
        .broker_check("project", "root", &child.id, "model-v2", 1)
        .is_err());
}

#[test]
fn aborted_child_debit_rolls_back_parent_charge() {
    let (_directory, store, parent) = setup();
    let request_id = Uuid::new_v4();
    let child = store
        .broker_delegate(
            "project",
            "root",
            &parent.id,
            Delegation {
                request_id,
                ..delegation("model-v1", 2, 4, 6)
            },
        )
        .unwrap();
    store
        .connection
        .execute_batch(
            "CREATE TEMP TRIGGER abort_child_debit
             BEFORE UPDATE ON broker_online_delegations
             BEGIN
                 SELECT RAISE(ABORT, 'simulated child debit failure');
             END;",
        )
        .unwrap();

    assert!(store
        .broker_claim("project", "root", &child.id, "model-v1", 3)
        .is_err());

    let listed = store.broker_list("project", "root").unwrap();
    let stored_parent = listed
        .iter()
        .find(|grant| grant.id == parent.id && grant.parent_id.is_none())
        .unwrap();
    let stored_child = listed.iter().find(|grant| grant.id == child.id).unwrap();

    assert_eq!(
        (stored_parent.requests, stored_parent.reserved_output_tokens),
        (0, 0)
    );
    assert_eq!(
        (stored_child.requests, stored_child.reserved_output_tokens),
        (0, 0)
    );
    assert_eq!(stored_child.parent_id.as_deref(), Some(parent.id.as_str()));
    let request_id = request_id.to_string();
    assert_eq!(
        stored_child.access_request_id.as_deref(),
        Some(request_id.as_str())
    );
    assert_eq!(stored_child.models, ["model-v1"]);
    assert_eq!(
        store
            .broker_check("project", "root", &child.id, "model-v1", 1)
            .unwrap()
            .id,
        child.id
    );
    assert!(store
        .broker_check("project", "root", &child.id, "model-v2", 1)
        .is_err());
}

#[test]
fn online_children_are_invisible_to_legacy_brokers() {
    let (_directory, store, parent) = setup();
    let child = store
        .broker_delegate(
            "project",
            "root",
            &parent.id,
            delegation("model-v1", 1, 2, 2),
        )
        .unwrap();
    let visible: bool = store
        .connection
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM broker_delegations WHERE id=?1)",
            [child.id],
            |r| r.get(0),
        )
        .unwrap();
    assert!(!visible);
}
