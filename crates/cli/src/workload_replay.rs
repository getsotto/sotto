use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{params, Transaction, TransactionBehavior};
use sha2::{Digest, Sha256};

use crate::agent_approvals::ApprovalStore;
use crate::error::{Error, Result};

impl ApprovalStore {
    pub(crate) fn consume_workload(&self, issuer_id: &str, expires_at: i64) -> Result<()> {
        let transaction =
            Transaction::new_unchecked(&self.connection, TransactionBehavior::Immediate)?;
        let now = unix_seconds()?;
        if issuer_id.is_empty() || expires_at <= now {
            return Err(unavailable());
        }

        transaction.execute_batch(
            "CREATE TABLE IF NOT EXISTS workload_replay (
                issuer_digest BLOB PRIMARY KEY NOT NULL,
                expires_at INTEGER NOT NULL
            )",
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
    fn rejects_expired_tokens_and_empty_ids() {
        let temp = tempfile::tempdir().unwrap();
        let store = ApprovalStore::open(temp.path()).unwrap();
        let now = unix_seconds().unwrap();

        assert_unavailable(store.consume_workload("expired-jti", now));
        assert_unavailable(store.consume_workload("", now + 60));
        store.consume_workload("expired-jti", now + 60).unwrap();
    }

    #[test]
    fn rejects_duplicates_after_reopening_and_prunes_expired_rows() {
        let temp = tempfile::tempdir().unwrap();
        let expires_at = unix_seconds().unwrap() + 60;
        let store = ApprovalStore::open(temp.path()).unwrap();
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

        let reopened = ApprovalStore::open(temp.path()).unwrap();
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
        let first = ApprovalStore::open(temp.path()).unwrap();
        let second = ApprovalStore::open(temp.path()).unwrap();
        let expires_at = unix_seconds().unwrap() + 60;
        let barrier = Barrier::new(2);
        let consume = |store: ApprovalStore| {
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
