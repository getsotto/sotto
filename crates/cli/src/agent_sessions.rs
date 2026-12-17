//! Project-scoped execution sessions stored alongside task approvals.

use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{params, Connection, OptionalExtension, Row, Transaction, TransactionBehavior};
use serde::Serialize;
use uuid::Uuid;

use crate::agent_approvals::ApprovalStore;
use crate::error::{Error, Result};

mod audit;
pub use audit::SessionEvent;
#[cfg(test)]
mod audit_tests;
mod fleet;
pub use fleet::{FleetCounts, FleetSession, SessionFleet};
mod revocation;
#[cfg(test)]
mod worker_tests;
mod workers;

#[derive(Debug, Serialize)]
pub struct RevocationTarget {
    pub session_id: String,
    pub already_revoked: bool,
}

pub struct NewSession {
    pub name: String,
    pub environment: String,
    pub tasks: BTreeMap<String, String>,
    pub ttl_seconds: u64,
    pub max_runs: u32,
}

#[derive(Debug, Serialize)]
pub struct AgentSession {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_remaining_runs: Option<u32>,
    pub name: String,
    pub environment: String,
    pub tasks: Vec<String>,
    pub expires_at_ms: i64,
    pub max_runs: u32,
    pub runs: u32,
    pub revoked: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SessionState {
    Revoked,
    Expired,
    Exhausted,
    Active,
}

impl SessionState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Revoked => "revoked",
            Self::Expired => "expired",
            Self::Exhausted => "exhausted",
            Self::Active => "active",
        }
    }
}

#[derive(Debug, Serialize)]
pub struct SessionStatus {
    pub session_id: String,
    pub parent_id: Option<String>,
    pub state: SessionState,
    pub remaining_runs: u32,
    pub expires_at_ms: i64,
}

impl AgentSession {
    fn lifecycle(&self, now: i64) -> (SessionState, u32) {
        let own_remaining = self.max_runs.saturating_sub(self.runs);
        let remaining = own_remaining.min(self.parent_remaining_runs.unwrap_or(own_remaining));
        if self.revoked {
            (SessionState::Revoked, 0)
        } else if self.expires_at_ms <= now {
            (SessionState::Expired, 0)
        } else if remaining == 0 {
            (SessionState::Exhausted, 0)
        } else {
            (SessionState::Active, remaining)
        }
    }
}

impl ApprovalStore {
    pub fn create_session(
        &self,
        project: &str,
        root: &str,
        spec: NewSession,
    ) -> Result<AgentSession> {
        validate_spec(project, root, &spec)?;
        let transaction =
            Transaction::new_unchecked(&self.connection, TransactionBehavior::Immediate)?;
        initialise_schema(&transaction)?;
        let session = AgentSession {
            id: Uuid::new_v4().to_string(),
            parent_id: None,
            parent_remaining_runs: None,
            name: spec.name,
            environment: spec.environment,
            tasks: spec.tasks.keys().cloned().collect(),
            expires_at_ms: now_ms()? + spec.ttl_seconds as i64 * 1_000,
            max_runs: spec.max_runs,
            runs: 0,
            revoked: false,
        };
        transaction.execute(
            "INSERT INTO agent_sessions
             (id, project_id, project_root, name, environment, expires_at_ms, max_runs)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                session.id,
                project,
                root,
                session.name,
                session.environment,
                session.expires_at_ms,
                session.max_runs
            ],
        )?;
        for (task, fingerprint) in spec.tasks {
            transaction.execute(
                "INSERT INTO agent_session_tasks (session_id, task_name, fingerprint)
                 VALUES (?1, ?2, ?3)",
                params![session.id, task, fingerprint],
            )?;
        }
        audit::record(&transaction, &session.id, "created", None)?;
        transaction.commit()?;
        Ok(session)
    }

    pub fn sessions(&self, project: &str, root: &str) -> Result<Vec<AgentSession>> {
        initialise_schema(&self.connection)?;
        let mut statement = self.connection.prepare(
            "SELECT id, name, environment, expires_at_ms, max_runs, runs, revoked, parent_id, parent_remaining_runs
             FROM agent_session_scopes WHERE project_id = ?1 AND project_root = ?2
             ORDER BY name, id",
        )?;
        let mut sessions = statement
            .query_map(params![project, root], read_session)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for session in &mut sessions {
            self.load_session_tasks(session)?;
        }
        Ok(sessions)
    }

    pub fn inspect_session(&self, project: &str, root: &str, id: &str) -> Result<AgentSession> {
        let mut session = self.session_metadata(project, root, id)?;
        self.load_session_tasks(&mut session)?;
        Ok(session)
    }

    pub fn session_status(&self, project: &str, root: &str, id: &str) -> Result<SessionStatus> {
        let session = self.session_metadata(project, root, id)?;
        let (state, remaining_runs) = session.lifecycle(now_ms()?);
        Ok(SessionStatus {
            session_id: session.id,
            parent_id: session.parent_id,
            state,
            remaining_runs,
            expires_at_ms: session.expires_at_ms,
        })
    }

    fn session_metadata(&self, project: &str, root: &str, id: &str) -> Result<AgentSession> {
        initialise_schema(&self.connection)?;
        self.connection
            .query_row(
                "SELECT id, name, environment, expires_at_ms, max_runs, runs, revoked, parent_id, parent_remaining_runs
             FROM agent_session_scopes WHERE project_id = ?1 AND project_root = ?2 AND id = ?3",
                params![project, root, id],
                read_session,
            )
            .optional()?
            .ok_or_else(unavailable)
    }

    /// Return live scope for a pinned MCP server. Inspection remains available after expiry.
    pub fn active_session(&self, project: &str, root: &str, id: &str) -> Result<AgentSession> {
        let session = self.inspect_session(project, root, id)?;
        if session.lifecycle(now_ms()?).0 != SessionState::Active {
            return Err(unavailable());
        }
        Ok(session)
    }

    pub fn check_session(
        &self,
        project: &str,
        root: &str,
        id: &str,
        environment: &str,
        task: &str,
        fingerprint: &str,
    ) -> Result<()> {
        initialise_schema(&self.connection)?;
        check_active(
            &self.connection,
            project,
            root,
            id,
            environment,
            task,
            fingerprint,
        )
        .map(|_| ())
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn claim_session(
        &self,
        project: &str,
        root: &str,
        id: &str,
        environment: &str,
        task: &str,
        fingerprint: &str,
        consume: impl FnOnce() -> Result<bool>,
    ) -> Result<bool> {
        // The callback uses this same connection, so its update shares the transaction.
        let transaction =
            Transaction::new_unchecked(&self.connection, TransactionBehavior::Immediate)?;
        initialise_schema(&transaction)?;
        let parent = check_active(
            &transaction,
            project,
            root,
            id,
            environment,
            task,
            fingerprint,
        )?;
        transaction.execute(
            "UPDATE agent_sessions SET runs = runs + 1 WHERE id = ?1",
            [parent.as_deref().unwrap_or(id)],
        )?;
        if parent.is_some() {
            transaction.execute(
                "UPDATE agent_workers SET runs = runs + 1 WHERE id = ?1",
                [id],
            )?;
        }
        if !consume()? {
            transaction.rollback()?;
            return Ok(false);
        }
        audit::record(&transaction, id, "claimed", Some(task))?;
        transaction.commit()?;
        Ok(true)
    }

    fn load_session_tasks(&self, session: &mut AgentSession) -> Result<()> {
        let mut statement = self.connection.prepare(
            "SELECT task_name FROM agent_scope_tasks WHERE session_id = ?1 ORDER BY task_name",
        )?;
        session.tasks = statement
            .query_map([&session.id], |row| row.get(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(())
    }
}

fn validate_spec(project: &str, root: &str, spec: &NewSession) -> Result<()> {
    if project.is_empty()
        || root.is_empty()
        || spec.environment.is_empty()
        || !(1..=64).contains(&spec.name.len())
        || !spec
            .name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
        || !(1..=86_400).contains(&spec.ttl_seconds)
        || !(1..=10_000).contains(&spec.max_runs)
        || !(1..=128).contains(&spec.tasks.len())
        || spec.tasks.iter().any(|(task, fingerprint)| {
            task.is_empty()
                || fingerprint.len() != 64
                || !fingerprint
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        })
    {
        return Err(Error::Input("invalid agent session specification".into()));
    }

    Ok(())
}

fn initialise_schema(connection: &Connection) -> Result<()> {
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS agent_sessions (
            id TEXT PRIMARY KEY NOT NULL,
            project_id TEXT NOT NULL,
            project_root TEXT NOT NULL,
            name TEXT NOT NULL,
            environment TEXT NOT NULL,
            expires_at_ms INTEGER NOT NULL,
            max_runs INTEGER NOT NULL,
            runs INTEGER NOT NULL DEFAULT 0,
            revoked INTEGER NOT NULL DEFAULT 0
        );
        CREATE TABLE IF NOT EXISTS agent_session_tasks (
            session_id TEXT NOT NULL REFERENCES agent_sessions(id),
            task_name TEXT NOT NULL,
            fingerprint TEXT NOT NULL,
            PRIMARY KEY (session_id, task_name)
        );
        -- Older CLIs must never see a worker as an independent root.
        CREATE TABLE IF NOT EXISTS agent_workers (
            id TEXT PRIMARY KEY NOT NULL,
            parent_id TEXT NOT NULL REFERENCES agent_sessions(id),
            name TEXT NOT NULL,
            expires_at_ms INTEGER NOT NULL,
            max_runs INTEGER NOT NULL,
            runs INTEGER NOT NULL DEFAULT 0,
            revoked INTEGER NOT NULL DEFAULT 0
        );
        CREATE INDEX IF NOT EXISTS agent_workers_parent ON agent_workers(parent_id);
        CREATE TABLE IF NOT EXISTS agent_worker_tasks (
            worker_id TEXT NOT NULL REFERENCES agent_workers(id),
            task_name TEXT NOT NULL,
            PRIMARY KEY (worker_id, task_name)
        );
        CREATE VIEW IF NOT EXISTS agent_session_scopes AS
            SELECT id, project_id, project_root, name, environment, expires_at_ms,
                   max_runs, runs, revoked, NULL AS parent_id, NULL AS parent_remaining_runs
            FROM agent_sessions
            UNION ALL
            SELECT w.id, p.project_id, p.project_root, w.name, p.environment,
                   MIN(w.expires_at_ms, p.expires_at_ms), w.max_runs, w.runs,
                   w.revoked OR p.revoked, p.id, p.max_runs - p.runs
            FROM agent_workers w JOIN agent_sessions p ON p.id = w.parent_id;
        CREATE VIEW IF NOT EXISTS agent_scope_tasks AS
            SELECT session_id, task_name, fingerprint FROM agent_session_tasks
            UNION ALL
            SELECT w.id, t.task_name, t.fingerprint FROM agent_workers w
            JOIN agent_worker_tasks wt ON wt.worker_id = w.id
            JOIN agent_session_tasks t ON t.session_id = w.parent_id AND t.task_name = wt.task_name;",
    )?;
    Ok(())
}

fn read_session(row: &Row<'_>) -> rusqlite::Result<AgentSession> {
    Ok(AgentSession {
        id: row.get(0)?,
        name: row.get(1)?,
        environment: row.get(2)?,
        tasks: Vec::new(),
        expires_at_ms: row.get(3)?,
        max_runs: row.get(4)?,
        runs: row.get(5)?,
        revoked: row.get(6)?,
        parent_id: row.get(7)?,
        parent_remaining_runs: row.get(8)?,
    })
}

fn check_active(
    connection: &Connection,
    project: &str,
    root: &str,
    id: &str,
    environment: &str,
    task: &str,
    fingerprint: &str,
) -> Result<Option<String>> {
    let found = connection.query_row(
        "SELECT session.parent_id FROM agent_session_scopes AS session
         JOIN agent_scope_tasks AS task ON task.session_id = session.id
         WHERE session.project_id = ?1 AND session.project_root = ?2 AND session.id = ?3
           AND session.environment = ?4 AND task.task_name = ?5 AND task.fingerprint = ?6
           AND (session.parent_id IS NULL OR session.parent_remaining_runs > 0)
           AND session.revoked = 0 AND session.expires_at_ms > ?7 AND session.runs < session.max_runs",
        params![project, root, id, environment, task, fingerprint, now_ms()?],
        |row| row.get(0),
    ).optional()?;
    found.ok_or_else(unavailable)
}

fn unavailable() -> Error {
    Error::Input("agent session is unavailable for this task".into())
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

    const FINGERPRINT: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    fn create(store: &ApprovalStore) -> AgentSession {
        store
            .create_session(
                "project",
                "root",
                NewSession {
                    name: "test-session".into(),
                    environment: "dev".into(),
                    tasks: BTreeMap::from([("build".into(), FINGERPRINT.into())]),
                    ttl_seconds: 60,
                    max_runs: 1,
                },
            )
            .unwrap()
    }

    #[test]
    fn lifecycle_precedence_at_expiry_and_run_limits() {
        let directory = tempfile::tempdir().unwrap();
        let store = ApprovalStore::open(directory.path()).unwrap();
        let mut session = create(&store);
        let expires = session.expires_at_ms;

        assert_eq!(session.lifecycle(expires - 1), (SessionState::Active, 1));
        assert_eq!(session.lifecycle(expires), (SessionState::Expired, 0));

        session.runs = session.max_runs;
        assert_eq!(session.lifecycle(expires - 1), (SessionState::Exhausted, 0));
        assert_eq!(session.lifecycle(expires), (SessionState::Expired, 0));

        session.revoked = true;
        assert_eq!(session.lifecycle(expires), (SessionState::Revoked, 0));
    }

    #[test]
    fn lifecycle_caps_remaining_runs_at_parent_budget() {
        let directory = tempfile::tempdir().unwrap();
        let store = ApprovalStore::open(directory.path()).unwrap();
        let mut session = create(&store);
        session.max_runs = 5;
        session.runs = 1;
        let now = session.expires_at_ms - 1;

        session.parent_remaining_runs = Some(3);
        assert_eq!(session.lifecycle(now), (SessionState::Active, 3));
        session.parent_remaining_runs = Some(5);
        assert_eq!(session.lifecycle(now), (SessionState::Active, 4));
        session.parent_remaining_runs = Some(0);
        assert_eq!(session.lifecycle(now), (SessionState::Exhausted, 0));
    }

    #[test]
    fn exact_scope_and_revocation() {
        let directory = tempfile::tempdir().unwrap();
        let store = ApprovalStore::open(directory.path()).unwrap();
        let session = create(&store);
        let id = &session.id;
        for (project, root, environment, task, fingerprint) in [
            ("other", "root", "dev", "build", FINGERPRINT),
            ("project", "other", "dev", "build", FINGERPRINT),
            ("project", "root", "prod", "build", FINGERPRINT),
            ("project", "root", "dev", "Build", FINGERPRINT),
            ("project", "root", "dev", "build", "changed"),
        ] {
            assert!(matches!(
                store.check_session(project, root, id, environment, task, fingerprint),
                Err(Error::Input(_))
            ));
        }
        store
            .check_session("project", "root", id, "dev", "build", FINGERPRINT)
            .unwrap();
        assert!(store.sessions("project", "other").unwrap().is_empty());
        assert_eq!(
            store.sessions("project", "root").unwrap()[0].tasks,
            ["build"]
        );
        assert!(store.inspect_session("project", "other", id).is_err());
        assert!(store.revoke_session("project", "other", id).is_err());
        store.revoke_session("project", "root", id).unwrap();
        assert!(
            store
                .inspect_session("project", "root", id)
                .unwrap()
                .revoked
        );
        assert!(matches!(
            store.check_session("project", "root", id, "dev", "build", FINGERPRINT),
            Err(Error::Input(_))
        ));
    }

    #[test]
    fn unavailable_journal_prevents_charging_but_allows_revocation() {
        let directory = tempfile::tempdir().unwrap();
        let store = ApprovalStore::open(directory.path()).unwrap();
        let session = create(&store);
        store
            .connection
            .execute_batch(
                "CREATE TRIGGER reject_event BEFORE INSERT ON agent_session_events
             BEGIN SELECT RAISE(ABORT, 'fixture'); END;",
            )
            .unwrap();

        assert!(store
            .claim_session(
                "project",
                "root",
                &session.id,
                "dev",
                "build",
                FINGERPRINT,
                || Ok(true)
            )
            .is_err());
        store
            .revoke_session("project", "root", &session.id)
            .unwrap();
        let inspected = store
            .inspect_session("project", "root", &session.id)
            .unwrap();
        assert_eq!(inspected.runs, 0);
        assert!(inspected.revoked);
        assert_eq!(
            store
                .session_audit("project", "root", None, 10)
                .unwrap()
                .len(),
            1
        );
    }

    #[test]
    fn batch_revocation_rolls_back_on_second_update_error() {
        let directory = tempfile::tempdir().unwrap();
        let store = ApprovalStore::open(directory.path()).unwrap();
        let ids = [create(&store).id, create(&store).id];
        store
            .connection
            .execute_batch(
                "CREATE TRIGGER reject_second_revocation BEFORE UPDATE OF revoked ON agent_sessions
                 WHEN EXISTS (SELECT 1 FROM agent_sessions WHERE revoked = 1)
                 BEGIN SELECT RAISE(ABORT, 'second update rejected'); END;",
            )
            .unwrap();

        let error = store
            .revoke_many("project", "root", "dev", &ids, true)
            .unwrap_err();
        assert!(error.to_string().contains("second update rejected"));
        let preview = store
            .revoke_many("project", "root", "dev", &ids, false)
            .unwrap();
        assert!(preview.iter().all(|target| !target.already_revoked));
        assert_eq!(
            store
                .session_audit("project", "root", None, 10)
                .unwrap()
                .len(),
            2
        );
    }

    #[test]
    fn batch_revocation_survives_audit_transaction_rollback() {
        let directory = tempfile::tempdir().unwrap();
        let store = ApprovalStore::open(directory.path()).unwrap();
        let ids = [create(&store).id, create(&store).id];
        store
            .connection
            .execute_batch(
                "CREATE TRIGGER reject_event BEFORE INSERT ON agent_session_events
                 BEGIN SELECT RAISE(ROLLBACK, 'audit unavailable'); END;",
            )
            .unwrap();

        let applied = store
            .revoke_many("project", "root", "dev", &ids, true)
            .unwrap();
        for (target, id) in applied.iter().zip(&ids) {
            assert_eq!(&target.session_id, id);
            assert!(!target.already_revoked);
        }
        let repeated = store
            .revoke_many("project", "root", "dev", &ids, true)
            .unwrap();
        assert!(repeated.iter().all(|target| target.already_revoked));
        assert_eq!(
            store
                .session_audit("project", "root", None, 10)
                .unwrap()
                .len(),
            2
        );
    }

    #[test]
    fn expired_session_never_consumes() {
        let directory = tempfile::tempdir().unwrap();
        let store = ApprovalStore::open(directory.path()).unwrap();
        let session = create(&store);
        store
            .connection
            .execute(
                "UPDATE agent_sessions SET expires_at_ms = 0 WHERE id = ?1",
                [&session.id],
            )
            .unwrap();
        assert!(matches!(
            store.claim_session(
                "project",
                "root",
                &session.id,
                "dev",
                "build",
                FINGERPRINT,
                || { panic!("expired session attempted to consume a grant") }
            ),
            Err(Error::Input(_))
        ));
    }

    #[test]
    fn claim_rolls_back_both_updates_on_false_and_error() {
        let directory = tempfile::tempdir().unwrap();
        let store = ApprovalStore::open(directory.path()).unwrap();
        let session = create(&store);
        store
            .approve("project", "root", "build", "dev", FINGERPRINT)
            .unwrap();
        let grant = store
            .matching_grant("project", "root", "build", "dev", FINGERPRINT)
            .unwrap()
            .unwrap();
        for outcome in [Ok(false), Err(Error::Input("test error".into())), Ok(true)] {
            let expected = outcome.as_ref().ok().copied();
            let committed = expected == Some(true);
            let result = store.claim_session(
                "project",
                "root",
                &session.id,
                "dev",
                "build",
                FINGERPRINT,
                || {
                    assert!(store.consume(
                        "project",
                        "root",
                        "build",
                        "dev",
                        FINGERPRINT,
                        grant
                    )?);
                    outcome
                },
            );
            assert_eq!(result.ok(), expected);
            assert_eq!(
                store
                    .inspect_session("project", "root", &session.id)
                    .unwrap()
                    .runs,
                u32::from(committed)
            );
            assert_eq!(
                store
                    .matching_grant("project", "root", "build", "dev", FINGERPRINT)
                    .unwrap(),
                if committed { None } else { Some(grant) }
            );
        }
    }

    #[test]
    fn concurrent_claims_cannot_share_the_last_slot() {
        let directory = tempfile::tempdir().unwrap();
        let store = ApprovalStore::open(directory.path()).unwrap();
        let session = create(&store);
        let barrier = Barrier::new(2);
        let results = std::thread::scope(|scope| {
            let claim = || {
                let store = ApprovalStore::open(directory.path()).unwrap();
                barrier.wait();
                store.claim_session(
                    "project",
                    "root",
                    &session.id,
                    "dev",
                    "build",
                    FINGERPRINT,
                    || Ok(true),
                )
            };
            let first = scope.spawn(claim);
            let second = scope.spawn(claim);
            [first.join().unwrap(), second.join().unwrap()]
        });
        assert!(matches!(
            results,
            [Ok(true), Err(Error::Input(_))] | [Err(Error::Input(_)), Ok(true)]
        ));
        assert_eq!(
            store
                .inspect_session("project", "root", &session.id)
                .unwrap()
                .runs,
            1
        );
    }
}
