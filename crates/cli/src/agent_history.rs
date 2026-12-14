//! Private, bounded history of project task outcomes.

use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rusqlite::{params, Connection};
use serde::Serialize;

use crate::agent_approvals::{ensure_database_file, private_directory, verify_private_file};
use crate::agent_runner::TaskRunOutcome;
use crate::error::{Error, Result};

const DIRECTORY: &str = "task-history";
const DATABASE: &str = "history.db";
const MAX_ENTRIES: usize = 1_000;

#[derive(Debug, Serialize)]
pub struct HistoryEntry {
    pub id: i64,
    pub finished_at_ms: i64,
    pub task_name: String,
    pub environment: String,
    pub status: String,
    pub exit_code: Option<i32>,
    pub duration_ms: u64,
}

pub fn record(
    data_dir: &Path,
    project_id: &str,
    root: &str,
    outcome: &TaskRunOutcome,
    duration_ms: u64,
) -> Result<()> {
    record_at(
        data_dir,
        project_id,
        root,
        outcome,
        duration_ms,
        SystemTime::now(),
    )
}

pub(crate) fn record_at(
    data_dir: &Path,
    project_id: &str,
    root: &str,
    outcome: &TaskRunOutcome,
    duration_ms: u64,
    finished_at: SystemTime,
) -> Result<()> {
    let finished_at_ms = finished_at
        .duration_since(UNIX_EPOCH)
        .map_err(|error| Error::Store(format!("reading task completion time: {error}")))?
        .as_millis();
    let finished_at_ms = i64::try_from(finished_at_ms)
        .map_err(|_| Error::Store("task completion time is out of range".into()))?;
    let duration_ms = i64::try_from(duration_ms)
        .map_err(|_| Error::Store("task duration is out of range".into()))?;
    let mut connection = open(data_dir)?;
    let transaction = connection.transaction()?;
    transaction.execute(
        "INSERT INTO history
            (project_id, project_root, finished_at_ms, task_name, environment, status, exit_code, duration_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            project_id,
            root,
            finished_at_ms,
            outcome.task_name,
            outcome.environment,
            outcome.status.as_str(),
            outcome.exit_code,
            duration_ms
        ],
    )?;
    transaction.execute(
        "DELETE FROM history WHERE id IN (
            SELECT id FROM history ORDER BY finished_at_ms DESC, id DESC LIMIT -1 OFFSET ?1
         )",
        [MAX_ENTRIES as i64],
    )?;
    transaction.commit()?;
    Ok(())
}

/// Format a completion time in milliseconds since the Unix epoch as UTC, for example
/// `2024-01-01T00:00:00.123Z`, for the plain-text history listing.
pub fn format_finished_at(finished_at_ms: i64) -> String {
    let secs = finished_at_ms.div_euclid(1000);
    let millis = finished_at_ms.rem_euclid(1000);
    let days = secs.div_euclid(86_400);
    let secs_of_day = secs.rem_euclid(86_400);
    let (hour, minute, second) = (
        secs_of_day / 3600,
        secs_of_day % 3600 / 60,
        secs_of_day % 60,
    );
    // Civil date from a day count (Howard Hinnant's days_from_civil, inverted).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{millis:03}Z")
}

pub fn list(
    data_dir: &Path,
    project_id: &str,
    root: &str,
    task: Option<&str>,
    environment: Option<&str>,
    limit: usize,
) -> Result<Vec<HistoryEntry>> {
    if !data_dir.try_exists()? {
        return Ok(Vec::new());
    }
    let connection = open(data_dir)?;
    let mut statement = connection.prepare(
        "SELECT id, finished_at_ms, task_name, environment, status, exit_code, duration_ms
         FROM history
         WHERE project_id = ?1 AND project_root = ?2
           AND (?3 IS NULL OR task_name = ?3)
           AND (?4 IS NULL OR environment = ?4)
         ORDER BY finished_at_ms DESC, id DESC LIMIT ?5",
    )?;
    let rows = statement.query_map(
        params![
            project_id,
            root,
            task,
            environment,
            limit.min(MAX_ENTRIES) as i64
        ],
        |row| {
            Ok(HistoryEntry {
                id: row.get(0)?,
                finished_at_ms: row.get(1)?,
                task_name: row.get(2)?,
                environment: row.get(3)?,
                status: row.get(4)?,
                exit_code: row.get(5)?,
                duration_ms: {
                    let duration: i64 = row.get(6)?;
                    u64::try_from(duration)
                        .map_err(|_| rusqlite::Error::IntegralValueOutOfRange(6, duration))?
                },
            })
        },
    )?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

#[cfg(any(test, windows))]
fn profile_history(profile: &Path, data: &Path) -> Result<std::path::PathBuf> {
    use sha2::{Digest, Sha256};
    // A custom store may be shared. Keep Windows history in the local user
    // profile and partition it by the canonical store path.
    std::fs::create_dir_all(data)?;
    let key = crate::agent_approvals::project_root_key(&data.canonicalize()?);
    let partition = format!("{:x}", Sha256::digest(key.as_bytes()));
    Ok(profile.join("sotto").join("history-stores").join(partition))
}

fn open(data_dir: &Path) -> Result<Connection> {
    #[cfg(windows)]
    let profile = std::env::var_os("LOCALAPPDATA")
        .map(std::path::PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .ok_or_else(|| Error::Io("local user profile unavailable".into()))?;
    #[cfg(windows)]
    let partition = profile_history(&profile, data_dir)?;
    #[cfg(windows)]
    let data_dir = partition.as_path();
    let path = private_directory(data_dir, DIRECTORY)?.join(DATABASE);
    ensure_database_file(&path)?;
    verify_private_file(&path)?;

    let connection = Connection::open(path)?;
    connection.busy_timeout(Duration::from_millis(250))?;
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS history (
             id INTEGER PRIMARY KEY,
             project_id TEXT NOT NULL,
             project_root TEXT NOT NULL,
             finished_at_ms INTEGER NOT NULL,
             task_name TEXT NOT NULL,
             environment TEXT NOT NULL,
             status TEXT NOT NULL,
             exit_code INTEGER,
             duration_ms INTEGER NOT NULL
         );
         CREATE INDEX IF NOT EXISTS history_completion ON history(finished_at_ms, id);",
    )?;
    Ok(connection)
}

#[cfg(test)]
mod tests {
    #[test]
    fn finished_at_is_shown_as_utc_with_milliseconds() {
        assert_eq!(
            super::format_finished_at(1_704_067_200_123),
            "2024-01-01T00:00:00.123Z"
        );
        assert_eq!(super::format_finished_at(0), "1970-01-01T00:00:00.000Z");
        // A leap day and the last millisecond of a day.
        assert_eq!(
            super::format_finished_at(951_868_799_999),
            "2000-02-29T23:59:59.999Z"
        );
    }

    use super::*;
    use crate::agent_approvals::ApprovalStore;
    use crate::agent_runner::TaskRunStatus;

    fn outcome(task: &str, environment: &str) -> TaskRunOutcome {
        TaskRunOutcome {
            task_name: task.into(),
            environment: environment.into(),
            status: TaskRunStatus::Completed,
            test_summary: None,
            exit_code: Some(0),
        }
    }

    #[test]
    fn profile_history_separates_store_overrides() {
        let profile = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let path = profile_history(profile.path(), &data.path().join("fresh")).unwrap();
        assert!(path.starts_with(profile.path()));
        assert_ne!(path, profile_history(profile.path(), other.path()).unwrap());
    }

    #[test]
    fn history_limits_by_completion_even_when_writes_arrive_out_of_order() {
        let data = tempfile::tempdir().unwrap();
        for (name, time) in [("recent", 20), ("older", 10)] {
            record_at(
                data.path(),
                "project",
                "root",
                &outcome(name, "dev"),
                1,
                UNIX_EPOCH + Duration::from_millis(time),
            )
            .unwrap();
        }
        let latest = list(data.path(), "project", "root", None, None, 1).unwrap();
        assert_eq!(latest[0].task_name, "recent");
        assert_eq!(latest[0].finished_at_ms, 20);
    }

    #[test]
    fn history_filters_exact_scope_task_and_environment_before_limiting() {
        let data = tempfile::tempdir().unwrap();
        let other_data = tempfile::tempdir().unwrap();
        let approvals = ApprovalStore::open(data.path()).unwrap();
        assert_eq!(approvals.data_dir(), data.path());
        let fingerprint = "a".repeat(64);
        approvals
            .approve("project", "path:01", "build", "dev", &fingerprint)
            .unwrap();

        for (project, root, task, environment, duration) in [
            ("project", "path:01", "build", "dev", 1),
            ("project", "path:01", "build", "dev", 2),
            ("project", "path:01", "build", "stage", 3),
            ("project", "path:01", "test", "dev", 4),
            ("project", "path:02", "build", "dev", 5),
            ("Project", "path:01", "build", "dev", 6),
        ] {
            record(
                data.path(),
                project,
                root,
                &outcome(task, environment),
                duration,
            )
            .unwrap();
        }

        let rows = list(data.path(), "project", "path:01", None, None, usize::MAX).unwrap();
        assert_eq!(
            rows.iter().map(|row| row.duration_ms).collect::<Vec<_>>(),
            [4, 3, 2, 1]
        );
        let rows = list(
            data.path(),
            "project",
            "path:01",
            Some("build"),
            Some("dev"),
            1,
        )
        .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].duration_ms, 2);
        assert_eq!(rows[0].status, "completed");
        assert_eq!(rows[0].exit_code, Some(0));
        assert!(rows[0].finished_at_ms > 0);
        assert!(
            list(other_data.path(), "project", "path:01", None, None, 10)
                .unwrap()
                .is_empty()
        );
        assert!(approvals
            .is_approved("project", "path:01", "build", "dev", &fingerprint)
            .unwrap());
    }

    #[test]
    fn retention_is_bounded_globally_by_id() {
        let data = tempfile::tempdir().unwrap();
        let result = outcome("build", "dev");
        record(data.path(), "old", "path:01", &result, 0).unwrap();
        for duration in 1..=MAX_ENTRIES as u64 {
            record(data.path(), "new", "path:02", &result, duration).unwrap();
        }

        assert!(list(data.path(), "old", "path:01", None, None, 1)
            .unwrap()
            .is_empty());
        let rows = list(data.path(), "new", "path:02", None, None, usize::MAX).unwrap();
        assert_eq!(rows.len(), MAX_ENTRIES);
        assert_eq!(rows[0].duration_ms, MAX_ENTRIES as u64);
        assert_eq!(rows.last().unwrap().duration_ms, 1);
        assert!(rows.windows(2).all(|pair| pair[0].id > pair[1].id));
        assert!(list(data.path(), "new", "path:02", None, None, 0)
            .unwrap()
            .is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn history_requires_owner_only_permissions() {
        use std::fs;
        use std::os::unix::fs::PermissionsExt;

        let data = tempfile::tempdir().unwrap();
        record(
            data.path(),
            "project",
            "path:01",
            &outcome("build", "dev"),
            1,
        )
        .unwrap();
        let directory = data.path().join(DIRECTORY);
        let database = directory.join(DATABASE);
        assert_eq!(
            fs::metadata(&directory).unwrap().permissions().mode() & 0o777,
            0o700
        );
        assert_eq!(
            fs::metadata(&database).unwrap().permissions().mode() & 0o777,
            0o600
        );

        fs::set_permissions(&database, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(list(data.path(), "project", "path:01", None, None, 1).is_err());
        fs::set_permissions(&database, fs::Permissions::from_mode(0o600)).unwrap();
        fs::set_permissions(&directory, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(record(
            data.path(),
            "project",
            "path:01",
            &outcome("build", "dev"),
            1
        )
        .is_err());
    }
}
