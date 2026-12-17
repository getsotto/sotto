use std::collections::BTreeSet;
use std::sync::Barrier;

use super::*;

const PROJECT: &str = "project";
const ROOT: &str = "/checkout";
const ENVIRONMENT: &str = "dev";
const BUILD_FINGERPRINT: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const TEST_FINGERPRINT: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

fn spec(
    name: impl Into<String>,
    environment: &str,
    tasks: &[(&str, &str)],
    ttl_seconds: u64,
    max_runs: u32,
) -> NewSession {
    NewSession {
        name: name.into(),
        environment: environment.into(),
        tasks: tasks
            .iter()
            .map(|&(task, fingerprint)| (task.to_owned(), fingerprint.to_owned()))
            .collect(),
        ttl_seconds,
        max_runs,
    }
}

fn worker(name: impl Into<String>, max_runs: u32, ttl_seconds: u64) -> NewSession {
    spec(
        name,
        ENVIRONMENT,
        &[("build", BUILD_FINGERPRINT)],
        ttl_seconds,
        max_runs,
    )
}

fn setup(max_runs: u32) -> (tempfile::TempDir, ApprovalStore, AgentSession) {
    let directory = tempfile::tempdir().unwrap();
    let store = ApprovalStore::open(directory.path()).unwrap();
    let parent = store
        .create_session(
            PROJECT,
            ROOT,
            spec(
                "parent",
                ENVIRONMENT,
                &[("build", BUILD_FINGERPRINT), ("test", TEST_FINGERPRINT)],
                600,
                max_runs,
            ),
        )
        .unwrap();
    (directory, store, parent)
}

fn worker_count(store: &ApprovalStore) -> i64 {
    store
        .connection
        .query_row("SELECT COUNT(*) FROM agent_workers", [], |row| row.get(0))
        .unwrap()
}

fn attempts(store: &ApprovalStore, id: &str) -> u32 {
    store.inspect_session(PROJECT, ROOT, id).unwrap().runs
}

fn claim_worker(store: &ApprovalStore, id: &str) -> Result<bool> {
    store.claim_session(
        PROJECT,
        ROOT,
        id,
        ENVIRONMENT,
        "build",
        BUILD_FINGERPRINT,
        || Ok(true),
    )
}

fn assert_input_error<T>(result: Result<T>) {
    assert!(matches!(result, Err(Error::Input(_))));
}

#[test]
fn worker_batches_allow_one_to_thirty_two_unique_names() {
    let (_directory, store, parent) = setup(1);
    assert!(parent.parent_id.is_none());

    assert_input_error(store.delegate_sessions(PROJECT, ROOT, &parent.id, Vec::new()));
    assert_input_error(store.delegate_sessions(
        PROJECT,
        ROOT,
        &parent.id,
        vec![worker("duplicate", 1, 60), worker("duplicate", 1, 60)],
    ));

    let too_many = (0..33)
        .map(|index| worker(format!("worker-{index}"), 1, 60))
        .collect();
    assert_input_error(store.delegate_sessions(PROJECT, ROOT, &parent.id, too_many));
    assert_eq!(worker_count(&store), 0);

    let one = store
        .delegate_sessions(PROJECT, ROOT, &parent.id, vec![worker("one", 1, 60)])
        .unwrap();
    assert_eq!(one.len(), 1);
    assert_eq!(one[0].parent_id.as_deref(), Some(parent.id.as_str()));

    let thirty_two = (0..32)
        .map(|index| worker(format!("batch-{index}"), 1, 60))
        .collect();
    let children = store
        .delegate_sessions(PROJECT, ROOT, &parent.id, thirty_two)
        .unwrap();
    let names: BTreeSet<_> = children.iter().map(|child| child.name.as_str()).collect();
    assert_eq!(children.len(), 32);
    assert_eq!(names.len(), 32);
}

#[test]
fn workers_inherit_scope_and_clip_ttl_and_attempts_individually() {
    let (_directory, store, parent) = setup(4);
    assert!(store
        .claim_session(
            PROJECT,
            ROOT,
            &parent.id,
            ENVIRONMENT,
            "build",
            BUILD_FINGERPRINT,
            || Ok(true),
        )
        .unwrap());

    let remaining = 3;
    let children = store
        .delegate_sessions(
            PROJECT,
            ROOT,
            &parent.id,
            vec![
                worker("first", remaining, 86_400),
                worker("second", remaining, 86_400),
            ],
        )
        .unwrap();

    assert_eq!(children.len(), 2);
    for child in &children {
        assert_eq!(child.parent_id.as_deref(), Some(parent.id.as_str()));
        assert_eq!(child.parent_remaining_runs, Some(remaining));
        assert_eq!(child.environment, ENVIRONMENT);
        assert_eq!(child.expires_at_ms, parent.expires_at_ms);
        assert_eq!(child.max_runs, remaining);
        assert_eq!(child.tasks, ["build"]);
        store
            .check_session(
                PROJECT,
                ROOT,
                &child.id,
                ENVIRONMENT,
                "build",
                BUILD_FINGERPRINT,
            )
            .unwrap();
    }

    let short_ttl_started = now_ms().unwrap();
    let short_ttl_worker = store
        .delegate_sessions(
            PROJECT,
            ROOT,
            &parent.id,
            vec![worker("short-ttl", remaining, 30)],
        )
        .unwrap()
        .remove(0);
    let short_ttl_finished = now_ms().unwrap();
    assert!(short_ttl_worker.expires_at_ms >= short_ttl_started + 30_000);
    assert!(short_ttl_worker.expires_at_ms <= short_ttl_finished + 30_000);

    assert_input_error(store.delegate_sessions(
        PROJECT,
        ROOT,
        &parent.id,
        vec![worker("over-budget", remaining + 1, 60)],
    ));
    assert_eq!(worker_count(&store), 3);
}

#[test]
fn delegation_does_not_launch_or_create_an_approval() {
    let (_directory, store, parent) = setup(3);
    assert_eq!(
        store
            .matching_grant(PROJECT, ROOT, "build", ENVIRONMENT, BUILD_FINGERPRINT)
            .unwrap(),
        None
    );

    let children = store
        .delegate_sessions(PROJECT, ROOT, &parent.id, vec![worker("worker", 2, 60)])
        .unwrap();

    assert_eq!(attempts(&store, &parent.id), 0);
    assert_eq!(attempts(&store, &children[0].id), 0);
    assert_eq!(
        store
            .matching_grant(PROJECT, ROOT, "build", ENVIRONMENT, BUILD_FINGERPRINT)
            .unwrap(),
        None
    );
}

#[test]
fn worker_claims_consume_the_shared_parent_budget() {
    let (_directory, store, parent) = setup(2);
    let children = store
        .delegate_sessions(
            PROJECT,
            ROOT,
            &parent.id,
            vec![worker("first", 2, 60), worker("second", 2, 60)],
        )
        .unwrap();

    assert!(claim_worker(&store, &children[0].id).unwrap());
    assert_eq!(attempts(&store, &parent.id), 1);
    assert_eq!(attempts(&store, &children[0].id), 1);
    assert_eq!(
        store
            .active_session(PROJECT, ROOT, &children[1].id)
            .unwrap()
            .parent_remaining_runs,
        Some(1)
    );

    assert!(claim_worker(&store, &children[1].id).unwrap());
    assert_eq!(attempts(&store, &parent.id), 2);
    assert_eq!(attempts(&store, &children[1].id), 1);
    assert!(store
        .active_session(PROJECT, ROOT, &children[0].id)
        .is_err());
    assert!(store
        .active_session(PROJECT, ROOT, &children[1].id)
        .is_err());
}

#[test]
fn concurrent_siblings_cannot_claim_the_parent_last_slot() {
    let (directory, store, parent) = setup(1);
    let children = store
        .delegate_sessions(
            PROJECT,
            ROOT,
            &parent.id,
            vec![worker("first", 1, 60), worker("second", 1, 60)],
        )
        .unwrap();

    let barrier = Barrier::new(2);
    let claim = |id: &str| {
        let store = ApprovalStore::open(directory.path()).unwrap();
        barrier.wait();
        claim_worker(&store, id)
    };
    let results = std::thread::scope(|scope| {
        let first = scope.spawn(|| claim(&children[0].id));
        let second = scope.spawn(|| claim(&children[1].id));
        [first.join().unwrap(), second.join().unwrap()]
    });

    assert!(matches!(
        results,
        [Ok(true), Err(Error::Input(_))] | [Err(Error::Input(_)), Ok(true)]
    ));
    assert_eq!(attempts(&store, &parent.id), 1);
    let runs = children
        .iter()
        .map(|child| attempts(&store, &child.id))
        .sum::<u32>();
    assert_eq!(runs, 1);
}

#[test]
fn failed_one_shot_consumption_rolls_back_parent_and_worker_runs() {
    let (_directory, store, parent) = setup(3);
    store
        .approve(PROJECT, ROOT, "build", ENVIRONMENT, BUILD_FINGERPRINT)
        .unwrap();
    let grant = store
        .matching_grant(PROJECT, ROOT, "build", ENVIRONMENT, BUILD_FINGERPRINT)
        .unwrap()
        .unwrap();
    let children = store
        .delegate_sessions(PROJECT, ROOT, &parent.id, vec![worker("worker", 2, 60)])
        .unwrap();
    let child_id = &children[0].id;

    for commit in [false, true] {
        let result = store
            .claim_session(
                PROJECT,
                ROOT,
                child_id,
                ENVIRONMENT,
                "build",
                BUILD_FINGERPRINT,
                || {
                    assert!(store.consume(
                        PROJECT,
                        ROOT,
                        "build",
                        ENVIRONMENT,
                        BUILD_FINGERPRINT,
                        grant
                    )?);
                    Ok(commit)
                },
            )
            .unwrap();
        assert_eq!(result, commit);
        for id in [&parent.id, child_id] {
            assert_eq!(attempts(&store, id), u32::from(commit));
        }
        let remaining = store
            .matching_grant(PROJECT, ROOT, "build", ENVIRONMENT, BUILD_FINGERPRINT)
            .unwrap();
        assert_eq!(remaining, (!commit).then_some(grant));
    }
    assert!(!store
        .consume(
            PROJECT,
            ROOT,
            "build",
            ENVIRONMENT,
            BUILD_FINGERPRINT,
            grant
        )
        .unwrap());
}

#[test]
fn parent_and_child_revocation_have_independent_scope() {
    let (_directory, store, parent) = setup(4);
    let children = store
        .delegate_sessions(
            PROJECT,
            ROOT,
            &parent.id,
            vec![worker("first", 2, 60), worker("second", 2, 60)],
        )
        .unwrap();

    store
        .revoke_session(PROJECT, ROOT, &children[0].id)
        .unwrap();
    assert!(store
        .active_session(PROJECT, ROOT, &children[0].id)
        .is_err());
    store
        .active_session(PROJECT, ROOT, &children[1].id)
        .unwrap();
    store.active_session(PROJECT, ROOT, &parent.id).unwrap();

    store.revoke_session(PROJECT, ROOT, &parent.id).unwrap();
    for child in &children {
        assert!(store.active_session(PROJECT, ROOT, &child.id).is_err());
        assert!(store
            .claim_session(
                PROJECT,
                ROOT,
                &child.id,
                ENVIRONMENT,
                "build",
                BUILD_FINGERPRINT,
                || panic!("revoked parent allowed a worker claim"),
            )
            .is_err());
    }
}

#[test]
fn workers_cannot_be_subdelegated_and_legacy_roots_do_not_list_them() {
    let (_directory, store, parent) = setup(4);
    let children = store
        .delegate_sessions(PROJECT, ROOT, &parent.id, vec![worker("worker", 2, 60)])
        .unwrap();
    let child = &children[0];

    assert_input_error(store.delegate_sessions(
        PROJECT,
        ROOT,
        &child.id,
        vec![worker("grandchild", 1, 30)],
    ));
    assert_eq!(worker_count(&store), 1);

    let legacy_ids: Vec<String> = {
        let mut statement = store
            .connection
            .prepare("SELECT id FROM agent_sessions WHERE project_id = ?1 AND project_root = ?2")
            .unwrap();
        statement
            .query_map([PROJECT, ROOT], |row| row.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    };
    assert_eq!(legacy_ids, vec![parent.id.clone()]);
    assert_eq!(store.sessions(PROJECT, ROOT).unwrap().len(), 2);

    let root_json = serde_json::to_value(&parent).unwrap();
    let child_json = serde_json::to_value(child).unwrap();
    assert!(root_json.get("parent_id").is_none());
    assert_eq!(
        child_json
            .get("parent_id")
            .and_then(serde_json::Value::as_str),
        Some(parent.id.as_str())
    );
}

#[test]
fn changed_fingerprints_and_wrong_scope_are_rejected() {
    let (_directory, store, parent) = setup(4);

    assert_input_error(store.delegate_sessions(
        PROJECT,
        ROOT,
        &parent.id,
        vec![spec(
            "wrong-environment",
            "prod",
            &[("build", BUILD_FINGERPRINT)],
            60,
            1,
        )],
    ));
    assert_input_error(store.delegate_sessions(
        PROJECT,
        ROOT,
        &parent.id,
        vec![spec(
            "changed-at-delegation",
            ENVIRONMENT,
            &[("build", TEST_FINGERPRINT)],
            60,
            1,
        )],
    ));
    assert_input_error(store.delegate_sessions(
        "other-project",
        ROOT,
        &parent.id,
        vec![worker("wrong-project", 1, 60)],
    ));
    assert_input_error(store.delegate_sessions(
        PROJECT,
        "/other-checkout",
        &parent.id,
        vec![worker("wrong-root", 1, 60)],
    ));

    let children = store
        .delegate_sessions(PROJECT, ROOT, &parent.id, vec![worker("valid", 1, 60)])
        .unwrap();
    let child_id = &children[0].id;
    store
        .check_session(
            PROJECT,
            ROOT,
            child_id,
            ENVIRONMENT,
            "build",
            BUILD_FINGERPRINT,
        )
        .unwrap();

    for (project, root, environment, task, fingerprint) in [
        (
            "other-project",
            ROOT,
            ENVIRONMENT,
            "build",
            BUILD_FINGERPRINT,
        ),
        (
            PROJECT,
            "/other-checkout",
            ENVIRONMENT,
            "build",
            BUILD_FINGERPRINT,
        ),
        (PROJECT, ROOT, "prod", "build", BUILD_FINGERPRINT),
        (PROJECT, ROOT, ENVIRONMENT, "build", TEST_FINGERPRINT),
        (PROJECT, ROOT, ENVIRONMENT, "test", TEST_FINGERPRINT),
    ] {
        assert_input_error(store.check_session(
            project,
            root,
            child_id,
            environment,
            task,
            fingerprint,
        ));
    }
}

#[test]
fn parent_expiry_immediately_invalidates_existing_workers() {
    let (_directory, store, parent) = setup(4);
    let children = store
        .delegate_sessions(PROJECT, ROOT, &parent.id, vec![worker("worker", 2, 60)])
        .unwrap();
    store
        .connection
        .execute(
            "UPDATE agent_sessions SET expires_at_ms = 0 WHERE id = ?1",
            [&parent.id],
        )
        .unwrap();

    assert!(store.active_session(PROJECT, ROOT, &parent.id).is_err());
    assert!(store
        .active_session(PROJECT, ROOT, &children[0].id)
        .is_err());
    assert!(store
        .claim_session(
            PROJECT,
            ROOT,
            &children[0].id,
            ENVIRONMENT,
            "build",
            BUILD_FINGERPRINT,
            || panic!("expired parent allowed a worker claim"),
        )
        .is_err());
    assert_input_error(store.delegate_sessions(
        PROJECT,
        ROOT,
        &parent.id,
        vec![worker("after-expiry", 1, 60)],
    ));
}

#[test]
fn a_failed_batch_leaves_no_partial_workers_or_tasks() {
    let (_directory, store, parent) = setup(4);
    let result = store.delegate_sessions(
        PROJECT,
        ROOT,
        &parent.id,
        vec![
            worker("created-first", 1, 60),
            spec(
                "invalid-second",
                ENVIRONMENT,
                &[("not-approved-by-parent", BUILD_FINGERPRINT)],
                60,
                1,
            ),
        ],
    );

    assert_input_error(result);
    assert_eq!(worker_count(&store), 0);
    let task_count: i64 = store
        .connection
        .query_row("SELECT COUNT(*) FROM agent_worker_tasks", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(task_count, 0);
    assert_eq!(store.sessions(PROJECT, ROOT).unwrap().len(), 1);
    assert_eq!(attempts(&store, &parent.id), 0);
}
