use super::{initialise_schema, now_ms, read_session, SessionState};
use crate::agent_approvals::ApprovalStore;
use crate::error::{Error, Result};
use rusqlite::params;
use serde::Serialize;

#[derive(Debug, Serialize)]
pub struct SessionFleet {
    pub version: u8,
    pub project_id: String,
    pub environment: Option<String>,
    pub counts: FleetCounts,
    pub sessions: Vec<FleetSession>,
}

#[derive(Debug, Default, Serialize)]
pub struct FleetCounts {
    pub active: usize,
    pub expired: usize,
    pub exhausted: usize,
    pub revoked: usize,
}

#[derive(Debug, Serialize)]
pub struct FleetSession {
    pub session_id: String,
    pub parent_id: Option<String>,
    pub environment: String,
    pub state: SessionState,
    pub remaining_runs: u32,
    pub expires_at_ms: i64,
}

impl ApprovalStore {
    pub fn session_fleet(
        &self,
        project: &str,
        root: &str,
        environment: Option<&str>,
    ) -> Result<SessionFleet> {
        if environment == Some("") {
            return Err(Error::MissingArgument(
                "--env requires a non-empty environment".into(),
            ));
        }
        initialise_schema(&self.connection)?;
        let mut statement = self.connection.prepare(
            "SELECT id, '', environment, expires_at_ms, max_runs, runs, revoked,
                    parent_id, parent_remaining_runs
             FROM agent_session_scopes
             WHERE project_id = ?1 AND project_root = ?2
               AND (?3 IS NULL OR environment = ?3)
             ORDER BY environment, id",
        )?;
        let now = now_ms()?;
        let mut counts = FleetCounts::default();
        let mut sessions = Vec::new();
        for session in statement.query_map(params![project, root, environment], read_session)? {
            let session = session?;
            let (state, remaining_runs) = session.lifecycle(now);
            match state {
                SessionState::Active => counts.active += 1,
                SessionState::Expired => counts.expired += 1,
                SessionState::Exhausted => counts.exhausted += 1,
                SessionState::Revoked => counts.revoked += 1,
            }
            sessions.push(FleetSession {
                session_id: session.id,
                parent_id: session.parent_id,
                environment: session.environment,
                state,
                remaining_runs,
                expires_at_ms: session.expires_at_ms,
            });
        }
        Ok(SessionFleet {
            version: 1,
            project_id: project.to_owned(),
            environment: environment.map(str::to_owned),
            counts,
            sessions,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn fleet_is_ordered_checkout_scoped_and_uses_effective_worker_lifecycle() {
        let directory = tempfile::tempdir().unwrap();
        let store = ApprovalStore::open(directory.path()).unwrap();
        initialise_schema(&store.connection).unwrap();
        store
            .connection
            .execute_batch(
                "INSERT INTO agent_sessions VALUES
                ('a', 'project', 'root', 'private', 'prod', 0, 3, 3, 0),
                ('c', 'project', 'root', 'private', 'dev', 9223372036854775806, 3, 2, 0),
                ('b', 'project', 'root', 'private', 'dev', 9223372036854775807, 3, 3, 0),
                ('d', 'project', 'root', 'private', 'prod', 0, 3, 3, 1),
                ('e', 'project', 'other', 'private', 'dev', 0, 3, 0, 0),
                ('f', 'other', 'root', 'private', 'dev', 0, 3, 0, 0);
             INSERT INTO agent_workers VALUES
                ('w', 'c', 'private', 9223372036854775807, 3, 0, 0),
                ('x', 'b', 'private', 9223372036854775807, 3, 0, 0),
                ('y', 'd', 'private', 9223372036854775807, 3, 0, 0);",
            )
            .unwrap();

        let fleet = store.session_fleet("project", "root", None).unwrap();
        let ids: Vec<_> = fleet
            .sessions
            .iter()
            .map(|row| row.session_id.as_str())
            .collect();
        assert_eq!(ids, ["b", "c", "w", "x", "a", "d", "y"]);
        let value = serde_json::to_value(fleet).unwrap();
        assert!(value["environment"].is_null());
        assert_eq!(
            value["counts"],
            json!({"active": 2, "expired": 1, "exhausted": 2, "revoked": 2})
        );

        let fleet = store.session_fleet("project", "root", Some("dev")).unwrap();
        assert_eq!(fleet.sessions.len(), 4);
        let value = serde_json::to_value(fleet).unwrap();
        assert_eq!(value["environment"], "dev");
        assert_eq!(
            value["sessions"][2],
            json!({
                "session_id": "w", "parent_id": "c", "environment": "dev",
                "state": "active", "remaining_runs": 1, "expires_at_ms": i64::MAX - 1
            })
        );
    }

    #[test]
    fn fleet_distinguishes_empty_results_from_an_empty_filter() {
        let directory = tempfile::tempdir().unwrap();
        let store = ApprovalStore::open(directory.path()).unwrap();
        assert!(store.session_fleet("project", "root", Some("")).is_err());
        let fleet = store
            .session_fleet("project", "root", Some("unknown"))
            .unwrap();
        assert_eq!(
            serde_json::to_value(fleet).unwrap(),
            json!({
                "version": 1, "project_id": "project", "environment": "unknown",
                "counts": {"active": 0, "expired": 0, "exhausted": 0, "revoked": 0},
                "sessions": []
            })
        );
    }
}
