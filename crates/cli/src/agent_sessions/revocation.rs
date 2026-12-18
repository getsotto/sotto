use std::collections::HashSet;

use rusqlite::{params, Transaction, TransactionBehavior};
use uuid::Uuid;

use super::{audit, initialise_schema, unavailable, RevocationTarget};
use crate::agent_approvals::ApprovalStore;
use crate::error::{Error, Result};

impl ApprovalStore {
    pub fn revoke_session(&self, project: &str, root: &str, id: &str) -> Result<()> {
        self.revoke_targets(project, root, None, std::iter::once(id), true)?;
        Ok(())
    }

    pub fn revoke_many(
        &self,
        project: &str,
        root: &str,
        environment: &str,
        ids: &[String],
        apply: bool,
    ) -> Result<Vec<RevocationTarget>> {
        if project.trim().is_empty() || root.trim().is_empty() || environment.trim().is_empty() {
            return Err(Error::Input(
                "revocation requires a project, checkout and environment".into(),
            ));
        }
        if !(1..=100).contains(&ids.len()) {
            return Err(Error::Input("expected 1 to 100 session IDs".into()));
        }
        let mut unique = HashSet::with_capacity(ids.len());
        for id in ids {
            let canonical = Uuid::parse_str(id).is_ok_and(|uuid| uuid.to_string() == *id);
            if !canonical || !unique.insert(id) {
                return Err(Error::Input(
                    "expected unique canonical lowercase session UUIDs".into(),
                ));
            }
        }
        self.revoke_targets(
            project,
            root,
            Some(environment),
            ids.iter().map(String::as_str),
            apply,
        )
    }

    fn revoke_targets<'a>(
        &self,
        project: &str,
        root: &str,
        environment: Option<&str>,
        ids: impl Iterator<Item = &'a str>,
        apply: bool,
    ) -> Result<Vec<RevocationTarget>> {
        // A preview only needs a consistent read. Reserve the writer for apply.
        let behaviour = if apply {
            TransactionBehavior::Immediate
        } else {
            TransactionBehavior::Deferred
        };
        let tx = Transaction::new_unchecked(&self.connection, behaviour)?;
        initialise_schema(&tx)?;
        let targets = ids
            .map(|id| resolve_target(&tx, project, root, environment, id))
            .collect::<Result<Vec<_>>>()?;
        if apply {
            let changed: Vec<_> = targets
                .iter()
                .filter(|(target, _)| !target.already_revoked)
                .collect();
            for (target, worker) in &changed {
                let statement = if *worker {
                    "UPDATE agent_workers SET revoked = 1 WHERE id = ?1"
                } else {
                    "UPDATE agent_sessions SET revoked = 1 WHERE id = ?1"
                };
                if tx.execute(statement, [&target.session_id])? != 1 {
                    return Err(unavailable());
                }
            }
            tx.commit()?;
            if !changed.is_empty() {
                self.audit_revocations(
                    changed
                        .into_iter()
                        .map(|(target, _)| target.session_id.as_str()),
                );
            }
        } else {
            tx.rollback()?;
        }
        Ok(targets.into_iter().map(|(target, _)| target).collect())
    }

    fn audit_revocations<'a>(&self, ids: impl Iterator<Item = &'a str>) {
        // Journal failures must leave the committed enforcement transaction intact.
        let record = || -> Result<()> {
            let journal = self.connection.unchecked_transaction()?;
            for id in ids {
                audit::record(&journal, id, "revoked", None)?;
            }
            journal.commit()?;
            Ok(())
        };
        if record().is_err() {
            use std::io::Write;
            let _ = writeln!(
                std::io::stderr(),
                "warning: session revoked without an audit entry"
            );
        }
    }
}

fn resolve_target(
    tx: &Transaction<'_>,
    project: &str,
    root: &str,
    environment: Option<&str>,
    id: &str,
) -> Result<(RevocationTarget, bool)> {
    // Use direct flags so a worker can still be explicitly revoked after its parent.
    let mut statement = tx.prepare_cached(
        "SELECT 0, revoked FROM agent_sessions
         WHERE project_id = ?1 AND project_root = ?2 AND id = ?3
           AND (?4 IS NULL OR environment = ?4)
         UNION ALL
         SELECT 1, w.revoked FROM agent_workers w
         JOIN agent_sessions p ON p.id = w.parent_id
         WHERE p.project_id = ?1 AND p.project_root = ?2 AND w.id = ?3
           AND (?4 IS NULL OR p.environment = ?4)",
    )?;
    let mut rows = statement.query(params![project, root, id, environment])?;
    let row = rows.next()?.ok_or_else(unavailable)?;
    let worker = row.get(0)?;
    let already_revoked = row.get(1)?;
    if rows.next()?.is_some() {
        return Err(unavailable());
    }
    Ok((
        RevocationTarget {
            session_id: id.to_owned(),
            already_revoked,
        },
        worker,
    ))
}
