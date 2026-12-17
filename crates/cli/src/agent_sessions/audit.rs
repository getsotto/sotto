//! Local metadata for committed session changes. Scope is derived from the session,
//! so the journal need not copy project paths, task arguments or fingerprints.

use super::*;

const LIMIT: usize = 1_000;

#[derive(Debug, Serialize)]
pub struct SessionEvent {
    pub id: i64,
    pub at_ms: i64,
    pub kind: String,
    pub session_id: String,
    pub parent_id: Option<String>,
    pub task: Option<String>,
}

fn initialise(connection: &Connection) -> Result<()> {
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS agent_session_events (
            id INTEGER PRIMARY KEY,
            at_ms INTEGER NOT NULL,
            kind TEXT NOT NULL,
            session_id TEXT NOT NULL,
            task TEXT
        );",
    )?;
    Ok(())
}

pub(super) fn record(
    tx: &Transaction<'_>,
    session: &str,
    kind: &str,
    task: Option<&str>,
) -> Result<()> {
    initialise(tx)?;
    tx.execute(
        "INSERT INTO agent_session_events (at_ms, kind, session_id, task) VALUES (?1, ?2, ?3, ?4)",
        params![now_ms()?, kind, session, task],
    )?;
    tx.execute(
        "DELETE FROM agent_session_events WHERE id <=
         (SELECT id FROM agent_session_events ORDER BY id DESC LIMIT 1 OFFSET ?1)",
        [LIMIT as i64],
    )?;
    Ok(())
}

impl ApprovalStore {
    /// Return retained events for this checkout, including expired and revoked sessions.
    pub fn session_audit(
        &self,
        project: &str,
        root: &str,
        session: Option<&str>,
        limit: usize,
    ) -> Result<Vec<SessionEvent>> {
        initialise_schema(&self.connection)?;
        initialise(&self.connection)?;
        let mut query = self.connection.prepare(
            "SELECT e.id, e.at_ms, e.kind, e.session_id, s.parent_id, e.task
             FROM agent_session_events e JOIN agent_session_scopes s ON s.id = e.session_id
             WHERE s.project_id = ?1 AND s.project_root = ?2
               AND (?3 IS NULL OR e.session_id = ?3)
             ORDER BY e.id DESC LIMIT ?4",
        )?;
        let rows = query.query_map(
            params![project, root, session, limit.min(LIMIT) as i64],
            |row| {
                Ok(SessionEvent {
                    id: row.get(0)?,
                    at_ms: row.get(1)?,
                    kind: row.get(2)?,
                    session_id: row.get(3)?,
                    parent_id: row.get(4)?,
                    task: row.get(5)?,
                })
            },
        )?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}
