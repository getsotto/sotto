use std::process::Command;
use std::sync::Barrier;
use std::thread;
use std::time::Instant;

use serde_json::{json, Value};
use sotto_cli::agent_approvals::ApprovalStore;
use sotto_cli::agent_sessions::NewSession;
use sotto_cli::broker_grants::Policy;
use sotto_cli::error::Error;

const PROJECT: &str = "benchmark";
const ROOT: &str = "/benchmark-checkout";
const ENVIRONMENT: &str = "dev";
const TASK: &str = "build";
const FINGERPRINT: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

#[test]
#[ignore = "performance benchmark for the release profile"]
fn agent_benchmarks() {
    println!(
        "{}",
        json!({
            "schema_version": 1,
            "debug_assertions": cfg!(debug_assertions),
            "cli_version_startup": cli_version_startup(),
            "delegated_worker_session_checks": delegated_worker_session_checks(),
            "broker_reservations": broker_reservations(),
        })
    );
}

fn cli_version_startup() -> Value {
    const SAMPLES: usize = 20;
    let directory = tempfile::tempdir().unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_sotto"));
    command
        .arg("--version")
        .current_dir(directory.path())
        .env_clear()
        .env("SOTTO_DATA_DIR", directory.path());

    let mut elapsed_ns = Vec::with_capacity(SAMPLES);
    for _ in 0..SAMPLES {
        let start = Instant::now();
        let output = command.output().unwrap();
        elapsed_ns.push(start.elapsed().as_nanos());
        assert!(output.status.success(), "{output:?}");
        assert!(output.stderr.is_empty(), "{output:?}");
        assert_eq!(
            std::str::from_utf8(&output.stdout).unwrap().trim_end(),
            concat!("sotto ", env!("CARGO_PKG_VERSION"))
        );
    }

    json!({ "sample_count": SAMPLES, "elapsed_ns": elapsed_ns })
}

fn delegated_worker_session_checks() -> Value {
    const WORKERS: usize = 4;
    const CHECKS_PER_WORKER: usize = 100;
    let directory = tempfile::tempdir().unwrap();
    let store = ApprovalStore::open(directory.path()).unwrap();
    let session = |name| NewSession {
        name,
        environment: ENVIRONMENT.into(),
        tasks: [(TASK.into(), FINGERPRINT.into())].into(),
        ttl_seconds: 600,
        max_runs: 1,
    };
    let parent = store
        .create_session(PROJECT, ROOT, session("parent".into()))
        .unwrap();
    let workers = store
        .delegate_sessions(
            PROJECT,
            ROOT,
            &parent.id,
            (0..WORKERS)
                .map(|index| session(format!("worker-{index}")))
                .collect(),
        )
        .unwrap();
    assert_eq!(workers.len(), WORKERS);

    let connections: Vec<_> = (0..WORKERS)
        .map(|_| ApprovalStore::open(directory.path()).unwrap())
        .collect();
    let start_gate = Barrier::new(WORKERS + 1);
    let elapsed = thread::scope(|scope| {
        let handles: Vec<_> = workers
            .iter()
            .zip(connections)
            .map(|(worker, connection)| {
                let start_gate = &start_gate;
                scope.spawn(move || {
                    start_gate.wait();
                    for _ in 0..CHECKS_PER_WORKER {
                        connection
                            .check_session(
                                PROJECT,
                                ROOT,
                                &worker.id,
                                ENVIRONMENT,
                                TASK,
                                FINGERPRINT,
                            )
                            .unwrap();
                    }
                })
            })
            .collect();
        let start = Instant::now();
        start_gate.wait();
        for handle in handles {
            handle.join().unwrap();
        }
        start.elapsed()
    });

    for worker in workers {
        let worker = store.inspect_session(PROJECT, ROOT, &worker.id).unwrap();
        assert_eq!(worker.parent_id.as_deref(), Some(parent.id.as_str()));
        assert_eq!(worker.runs, 0);
    }
    assert_eq!(
        store
            .inspect_session(PROJECT, ROOT, &parent.id)
            .unwrap()
            .runs,
        0
    );

    json!({
        "sample_count": WORKERS * CHECKS_PER_WORKER,
        "workers": WORKERS,
        "checks_per_worker": CHECKS_PER_WORKER,
        "elapsed_ns": elapsed.as_nanos(),
    })
}

fn broker_reservations() -> Value {
    const SAMPLES: u32 = 400;
    const TOKENS: u32 = 8;
    const MODEL: &str = "benchmark-model";
    let directory = tempfile::tempdir().unwrap();
    let store = ApprovalStore::open(directory.path()).unwrap();
    let grant = store
        .broker_create(
            PROJECT,
            ROOT,
            Policy {
                provider: "openai".into(),
                credential: "BENCHMARK_API_KEY".into(),
                environment: ENVIRONMENT.into(),
                vault_binding: "benchmark".into(),
                models: vec![MODEL.into()],
                ttl_seconds: 600,
                max_requests: SAMPLES,
                max_output_tokens: TOKENS,
                total_output_tokens: SAMPLES * TOKENS,
            },
        )
        .unwrap();

    let start = Instant::now();
    for _ in 0..SAMPLES {
        store
            .broker_claim(PROJECT, ROOT, &grant.id, MODEL, TOKENS)
            .unwrap();
    }
    let elapsed = start.elapsed();

    assert!(matches!(
        store.broker_claim(PROJECT, ROOT, &grant.id, MODEL, TOKENS),
        Err(Error::Input(_))
    ));
    let grants = store.broker_list(PROJECT, ROOT).unwrap();
    assert_eq!(grants.len(), 1);
    assert_eq!(grants[0].id, grant.id);
    assert_eq!(grants[0].requests, SAMPLES);
    assert_eq!(grants[0].reserved_output_tokens, SAMPLES * TOKENS);

    json!({
        "sample_count": SAMPLES,
        "elapsed_ns": elapsed.as_nanos(),
        "reservations_per_second": f64::from(SAMPLES) / elapsed.as_secs_f64(),
    })
}
