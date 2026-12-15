use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{params, Transaction, TransactionBehavior};
use sha2::{Digest, Sha256};

use crate::agent_approvals::{ensure_database_file, private_directory, verify_private_file};
use crate::error::{Error, Result};

// Scoped MCP launches fail fast on contention. Never reserve their approvals database
// for identity checks, even when rechecking an already consumed assertion.
pub(crate) struct ReplayStore {
    connection: rusqlite::Connection,
}
impl ReplayStore {
    pub(crate) fn open(data_dir: &std::path::Path) -> Result<Self> {
        let path = private_directory(data_dir, "workload-identities")?.join("replay.db");
        ensure_database_file(&path)?;
        verify_private_file(&path)?;
        let connection = rusqlite::Connection::open(path)?;
        connection.busy_timeout(std::time::Duration::from_secs(5))?;
        Ok(Self { connection })
    }

    pub(crate) fn consume_workload(&self, issuer_id: &str, expires_at: i64) -> Result<()> {
        self.consume_with_clock(issuer_id, expires_at, unix_seconds)
    }

    fn consume_with_clock(
        &self,
        issuer_id: &str,
        expires_at: i64,
        clock: impl FnOnce() -> Result<i64>,
    ) -> Result<()> {
        let transaction =
            Transaction::new_unchecked(&self.connection, TransactionBehavior::Immediate)?;
        let now = clock()?;
        if issuer_id.is_empty() || expires_at <= now {
            return Err(unavailable());
        }

        transaction.execute_batch(
            "CREATE TABLE IF NOT EXISTS workload_replay (
                issuer_digest BLOB PRIMARY KEY NOT NULL,
                expires_at INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS workload_pruning (
                singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
                last_expiry INTEGER NOT NULL
            )",
        )?;
        // Never accept assertions while the clock makes a pruned token valid again.
        // Persist the greatest expiry actually removed, even across process restarts.
        let floor: i64 = transaction.query_row(
            "SELECT COALESCE(MAX(last_expiry), 0) FROM workload_pruning",
            [],
            |row| row.get(0),
        )?;
        if now < floor {
            return Err(unavailable());
        }
        transaction.execute(
            "INSERT OR REPLACE INTO workload_pruning (singleton, last_expiry)
             SELECT 1, MAX(expires_at) FROM workload_replay WHERE expires_at <= ?1
             HAVING MAX(expires_at) > ?2",
            params![now, floor],
        )?;
        transaction.execute("DELETE FROM workload_replay WHERE expires_at <= ?1", [now])?;
        let digest: [u8; 32] = Sha256::digest(issuer_id.as_bytes()).into();
        let inserted = transaction.execute(
            "INSERT INTO workload_replay (issuer_digest, expires_at) VALUES (?1, ?2)
             ON CONFLICT (issuer_digest) DO NOTHING",
            params![&digest[..], expires_at],
        )?;
        transaction.commit()?;
        if inserted == 0 {
            return Err(unavailable());
        }
        Ok(())
    }
}

fn unavailable() -> Error {
    Error::Input("workload token is unavailable for this request".into())
}

fn unix_seconds() -> Result<i64> {
    let elapsed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| unavailable())?;
    i64::try_from(elapsed.as_secs()).map_err(|_| unavailable())
}

#[cfg(test)]
mod tests {
    use std::sync::Barrier;

    use super::*;

    fn assert_unavailable(result: Result<()>) {
        assert!(matches!(result, Err(Error::Input(message))
            if message == "workload token is unavailable for this request"));
    }

    #[test]
    fn pruning_survives_clock_rollback_and_restart() {
        let temp = tempfile::tempdir().unwrap();
        let store = ReplayStore::open(temp.path()).unwrap();
        store
            .consume_with_clock("original", 1200, || Ok(1000))
            .unwrap();
        store
            .consume_with_clock("later", 1400, || Ok(1250))
            .unwrap();
        drop(store);
        let reopened = ReplayStore::open(temp.path()).unwrap();
        assert_unavailable(reopened.consume_with_clock("original", 1200, || Ok(1100)));
        reopened
            .consume_with_clock("fresh", 1400, || Ok(1200))
            .unwrap();
    }

    #[test]
    fn replay_writes_are_independent_of_task_approval_locks() {
        let temp = tempfile::tempdir().unwrap();
        let approvals = crate::agent_approvals::ApprovalStore::open(temp.path()).unwrap();
        let replay = ReplayStore::open(temp.path()).unwrap();
        replay
            .connection
            .busy_timeout(std::time::Duration::ZERO)
            .unwrap();
        let _claim =
            Transaction::new_unchecked(&approvals.connection, TransactionBehavior::Immediate)
                .unwrap();
        replay
            .consume_workload("fresh", unix_seconds().unwrap() + 60)
            .unwrap();
    }

    #[test]
    fn rejects_expired_tokens_and_empty_ids() {
        let temp = tempfile::tempdir().unwrap();
        let store = ReplayStore::open(temp.path()).unwrap();
        let now = unix_seconds().unwrap();

        assert_unavailable(store.consume_workload("expired-jti", now));
        assert_unavailable(store.consume_workload("", now + 60));
        store.consume_workload("expired-jti", now + 60).unwrap();
    }

    #[test]
    fn rejects_duplicates_after_reopening_and_prunes_expired_rows() {
        let temp = tempfile::tempdir().unwrap();
        let expires_at = unix_seconds().unwrap() + 60;
        let store = ReplayStore::open(temp.path()).unwrap();
        store.consume_workload("used-jti", expires_at).unwrap();
        let stored_digest: Vec<u8> = store
            .connection
            .query_row("SELECT issuer_digest FROM workload_replay", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(stored_digest, Sha256::digest(b"used-jti").to_vec());
        store
            .connection
            .execute(
                "INSERT INTO workload_replay (issuer_digest, expires_at) VALUES (?1, 0)",
                [&[0_u8; 32][..]],
            )
            .unwrap();
        drop(store);

        let reopened = ReplayStore::open(temp.path()).unwrap();
        assert_unavailable(reopened.consume_workload("used-jti", expires_at));
        let remaining: i64 = reopened
            .connection
            .query_row("SELECT count(*) FROM workload_replay", [], |row| row.get(0))
            .unwrap();
        assert_eq!(remaining, 1);
    }

    #[test]
    fn concurrent_connections_consume_a_workload_only_once() {
        let temp = tempfile::tempdir().unwrap();
        let first = ReplayStore::open(temp.path()).unwrap();
        let second = ReplayStore::open(temp.path()).unwrap();
        let expires_at = unix_seconds().unwrap() + 60;
        let barrier = Barrier::new(2);
        let consume = |store: ReplayStore| {
            barrier.wait();
            store.consume_workload("shared-jti", expires_at)
        };

        let (first_result, second_result) = std::thread::scope(|scope| {
            let worker = scope.spawn(|| consume(first));
            let second_result = consume(second);
            (worker.join().unwrap(), second_result)
        });
        let rejected = if first_result.is_ok() {
            second_result
        } else {
            second_result.unwrap();
            first_result
        };
        assert_unavailable(rejected);
    }
}
