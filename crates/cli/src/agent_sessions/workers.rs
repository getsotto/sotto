use std::collections::BTreeSet;

use super::*;

impl ApprovalStore {
    /// Create workers in input order. Their individual limits compete for the same
    /// parent budget. No launch or task approval is reserved during provisioning.
    pub fn delegate_sessions(
        &self,
        project: &str,
        root: &str,
        parent_id: &str,
        specs: Vec<NewSession>,
    ) -> Result<Vec<AgentSession>> {
        if !(1..=32).contains(&specs.len()) {
            return Err(Error::Input("expected between 1 and 32 workers".into()));
        }
        let mut names = BTreeSet::new();
        for spec in &specs {
            validate_spec(project, root, spec)?;
            if !names.insert(&spec.name) {
                return Err(Error::Input("duplicate worker name".into()));
            }
        }

        let tx = Transaction::new_unchecked(&self.connection, TransactionBehavior::Immediate)?;
        initialise_schema(&tx)?;
        let parent = self.active_session(project, root, parent_id)?;
        if parent.parent_id.is_some() {
            return Err(unavailable());
        }
        let now = now_ms()?;
        let mut workers = Vec::with_capacity(specs.len());
        for spec in specs {
            if spec.environment != parent.environment
                || spec.max_runs > parent.max_runs - parent.runs
            {
                return Err(unavailable());
            }
            let id = Uuid::new_v4().to_string();
            let expiry = parent
                .expires_at_ms
                .min(now + spec.ttl_seconds as i64 * 1000);
            tx.execute(
                "INSERT INTO agent_workers (id, parent_id, name, expires_at_ms, max_runs)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![id, parent_id, spec.name, expiry, spec.max_runs],
            )?;
            for (task, fingerprint) in spec.tasks {
                let added = tx.execute(
                    "INSERT INTO agent_worker_tasks (worker_id, task_name)
                     SELECT ?1, task_name FROM agent_session_tasks
                     WHERE session_id = ?2 AND task_name = ?3 AND fingerprint = ?4",
                    params![id, parent_id, task, fingerprint],
                )?;
                if added != 1 {
                    return Err(unavailable());
                }
            }
            audit::record(&tx, &id, "delegated", None)?;
            workers.push(self.inspect_session(project, root, &id)?);
        }
        let finished = now_ms()?;
        if workers.iter().any(|w| w.expires_at_ms <= finished) {
            return Err(unavailable());
        }
        tx.commit()?;
        Ok(workers)
    }
}
