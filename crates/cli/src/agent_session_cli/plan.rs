use std::io::{self, Read};
use std::path::Path;

use serde::Deserialize;
use sotto_cli::agent_sessions::NewSession;
use sotto_cli::error::{Error, Result};

const MAX_PLAN_BYTES: usize = 64 * 1024;
const MAX_WORKERS: usize = 32;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Worker {
    name: String,
    tasks: Vec<String>,
    ttl: String,
    max_runs: u32,
}

pub(super) fn read_specs(root: &Path, environment: &str) -> Result<Vec<NewSession>> {
    let mut input = Vec::new();
    io::stdin()
        .lock()
        .take((MAX_PLAN_BYTES + 1) as u64)
        .read_to_end(&mut input)
        .map_err(|_| Error::Input("could not read worker plan from stdin".into()))?;
    if input.len() > MAX_PLAN_BYTES {
        return Err(Error::Input("worker plan exceeds 64 KiB".into()));
    }

    let workers: Vec<Worker> = serde_json::from_slice(&input)
        .map_err(|_| Error::Input("invalid worker plan JSON".into()))?;
    if !(1..=MAX_WORKERS).contains(&workers.len()) {
        return Err(Error::Input(
            "worker plan must contain 1 to 32 workers".into(),
        ));
    }

    workers
        .into_iter()
        .enumerate()
        .map(|(index, worker)| {
            let number = index + 1;
            let ttl = super::lifetime(&worker.ttl)
                .map_err(|_| Error::Input(format!("worker {number} has an invalid lifetime")))?;
            if !(1..=10_000).contains(&worker.max_runs) {
                return Err(Error::Input(format!(
                    "worker {number} has an invalid run limit"
                )));
            }
            super::session_spec(
                root,
                environment,
                &worker.name,
                &worker.tasks,
                ttl,
                worker.max_runs,
            )
            .map_err(|_| {
                Error::Input(format!(
                    "worker {number} has an invalid session specification"
                ))
            })
        })
        .collect()
}
