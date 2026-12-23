//! Private, bounded history of project task outcomes.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rusqlite::{params, Connection, TransactionBehavior};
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
    pub source: Option<String>,
    pub session_id: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct FailureSummary<'a> {
    pub examined: usize,
    pub groups: Vec<FailureGroup<'a>>,
}

#[derive(Debug, Serialize)]
pub struct FailureGroup<'a> {
    pub task_name: &'a str,
    pub environment: &'a str,
    pub failed: usize,
    pub timed_out: usize,
    pub could_not_start: usize,
    pub wait_failed: usize,
    pub latest_failure_at_ms: i64,
}

pub fn summarise_failures(rows: &[HistoryEntry]) -> FailureSummary<'_> {
    let mut groups = BTreeMap::new();
    for row in rows {
        let task_name = row.task_name.as_str();
        let environment = row.environment.as_str();
        let count = match row.status.as_str() {
            "failed" => |group: &mut FailureGroup<'_>| group.failed += 1,
            "timed_out" => |group: &mut FailureGroup<'_>| group.timed_out += 1,
            "could_not_start" => |group: &mut FailureGroup<'_>| group.could_not_start += 1,
            "wait_failed" => |group: &mut FailureGroup<'_>| group.wait_failed += 1,
            _ => continue,
        };
        let group = groups
            .entry((task_name, environment))
            .or_insert(FailureGroup {
                task_name,
                environment,
                failed: 0,
                timed_out: 0,
                could_not_start: 0,
                wait_failed: 0,
                latest_failure_at_ms: row.finished_at_ms,
            });
        count(group);
        group.latest_failure_at_ms = group.latest_failure_at_ms.max(row.finished_at_ms);
    }
    FailureSummary {
        examined: rows.len(),
        groups: groups.into_values().collect(),
    }
}

pub(crate) struct RunContext<'a> {
    pub source: &'a str,
    pub session_id: Option<&'a str>,
}

#[derive(Default)]
pub struct HistoryFilter<'a> {
    pub source: Option<&'a str>,
    pub session_id: Option<&'a str>,
    pub min_duration_ms: Option<i64>,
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
        None,
    )
}

pub(crate) fn record_at(
    data_dir: &Path,
    project_id: &str,
    root: &str,
    outcome: &TaskRunOutcome,
    duration_ms: u64,
    finished_at: SystemTime,
    context: Option<RunContext<'_>>,
) -> Result<()> {
    let finished_at_ms = finished_at
        .duration_since(UNIX_EPOCH)
        .map_err(|error| Error::Store(format!("reading task completion time: {error}")))?
        .as_millis();
    let finished_at_ms = i64::try_from(finished_at_ms)
        .map_err(|_| Error::Store("task completion time is out of range".into()))?;
    let duration_ms = i64::try_from(duration_ms)
        .map_err(|_| Error::Store("task duration is out of range".into()))?;
    let (source, session_id) = context
        .map(|context| (Some(context.source), context.session_id))
        .unwrap_or_default();
    let mut connection = open(data_dir)?;
    let transaction = connection.transaction()?;
    transaction.execute(
        "INSERT INTO history
            (project_id, project_root, finished_at_ms, task_name, environment, status, exit_code, duration_ms, source, session_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            project_id,
            root,
            finished_at_ms,
            outcome.task_name,
            outcome.environment,
            outcome.status.as_str(),
            outcome.exit_code,
            duration_ms,
            source,
            session_id,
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

pub fn list(
    data_dir: &Path,
    project_id: &str,
    root: &str,
    task: Option<&str>,
    environment: Option<&str>,
    limit: usize,
) -> Result<Vec<HistoryEntry>> {
    list_filtered(
        data_dir,
        project_id,
        root,
        task,
        environment,
        limit,
        HistoryFilter::default(),
    )
}

pub fn list_filtered(
    data_dir: &Path,
    project_id: &str,
    root: &str,
    task: Option<&str>,
    environment: Option<&str>,
    limit: usize,
    filter: HistoryFilter<'_>,
) -> Result<Vec<HistoryEntry>> {
    if !data_dir.try_exists()? {
        return Ok(Vec::new());
    }
    let connection = open(data_dir)?;
    let mut statement = connection.prepare(
        "SELECT id, finished_at_ms, task_name, environment, status, exit_code, duration_ms, source, session_id
         FROM history
         WHERE project_id = ?1 AND project_root = ?2
           AND (?3 IS NULL OR task_name = ?3)
           AND (?4 IS NULL OR environment = ?4)
           AND (?5 IS NULL OR source = ?5)
           AND (?6 IS NULL OR session_id = ?6)
           AND (?7 IS NULL OR duration_ms >= ?7)
         ORDER BY finished_at_ms DESC, id DESC LIMIT ?8",
    )?;
    let rows = statement.query_map(
        params![
            project_id,
            root,
            task,
            environment,
            filter.source,
            filter.session_id,
            filter.min_duration_ms,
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
                source: row.get(7)?,
                session_id: row.get(8)?,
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

    let mut connection = Connection::open(path)?;
    connection.busy_timeout(Duration::from_millis(250))?;
    initialise_schema(&mut connection)?;
    Ok(connection)
}

fn attribution_columns(connection: &Connection) -> Result<(bool, bool)> {
    Ok(connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('history') WHERE name = 'source'),
                EXISTS(SELECT 1 FROM pragma_table_info('history') WHERE name = 'session_id')",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?)
}

fn initialise_schema(connection: &mut Connection) -> Result<()> {
    if attribution_columns(connection)? == (true, true) {
        return Ok(());
    }

    // Recheck after taking the write lock in case another connection migrated first.
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    transaction.execute_batch(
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
    let (has_source, has_session_id) = attribution_columns(&transaction)?;
    if !has_source {
        transaction.execute("ALTER TABLE history ADD COLUMN source TEXT", [])?;
    }
    if !has_session_id {
        transaction.execute("ALTER TABLE history ADD COLUMN session_id TEXT", [])?;
    }
    transaction.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests {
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
    fn legacy_schema_migrates_and_keeps_attribution_null() {
        let mut connection = Connection::open_in_memory().unwrap();
        connection.execute_batch(
            "CREATE TABLE history (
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
            INSERT INTO history VALUES (1, 'project', 'root', 10, 'build', 'dev', 'completed', 0, 1);",
        ).unwrap();

        initialise_schema(&mut connection).unwrap();
        initialise_schema(&mut connection).unwrap();
        let row: (String, Option<String>, Option<String>) = connection
            .query_row(
                "SELECT task_name, source, session_id FROM history WHERE id = 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
        assert_eq!(row, ("build".into(), None, None));
    }

    #[test]
    fn attribution_filters_are_exact_and_apply_before_limiting() {
        let data = tempfile::tempdir().unwrap();
        for (time, source, session_id) in [
            (10, "mcp", Some("session")),
            (20, "cli", Some("session")),
            (30, "mcp", Some("Session")),
            (40, "mcp", None),
        ] {
            record_at(
                data.path(),
                "project",
                "root",
                &outcome("build", "dev"),
                1,
                UNIX_EPOCH + Duration::from_millis(time),
                Some(RunContext { source, session_id }),
            )
            .unwrap();
        }
        record(data.path(), "project", "root", &outcome("build", "dev"), 1).unwrap();

        for (source, session_id, expected) in [
            (Some("mcp"), Some("session"), 10),
            (None, Some("session"), 20),
            (Some("mcp"), None, 40),
        ] {
            let rows = list_filtered(
                data.path(),
                "project",
                "root",
                Some("build"),
                Some("dev"),
                1,
                HistoryFilter {
                    source,
                    session_id,
                    ..HistoryFilter::default()
                },
            )
            .unwrap();
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].finished_at_ms, expected);
            assert_eq!(
                rows[0].source.as_deref(),
                Some(if expected == 20 { "cli" } else { "mcp" })
            );
            assert_eq!(
                rows[0].session_id.as_deref(),
                if expected == 40 {
                    None
                } else {
                    Some("session")
                }
            );
        }
        let rows = list(data.path(), "project", "root", None, None, 1).unwrap();
        assert_eq!(
            (rows[0].source.as_deref(), rows[0].session_id.as_deref()),
            (None, None)
        );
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
                None,
            )
            .unwrap();
        }
        let latest = list(data.path(), "project", "root", None, None, 1).unwrap();
        assert_eq!(latest[0].task_name, "recent");
        assert_eq!(latest[0].finished_at_ms, 20);
    }

    #[test]
    fn history_limits_tied_completions_by_descending_id() {
        let data = tempfile::tempdir().unwrap();
        let finished_at = UNIX_EPOCH + Duration::from_millis(20);
        for name in ["first", "second", "third"] {
            record_at(
                data.path(),
                "project",
                "root",
                &outcome(name, "dev"),
                1,
                finished_at,
                None,
            )
            .unwrap();
        }

        let all = list(data.path(), "project", "root", None, None, 3).unwrap();
        let limited = list(data.path(), "project", "root", None, None, 2).unwrap();
        assert_eq!(
            all.iter().map(|entry| entry.id).collect::<Vec<_>>(),
            [3, 2, 1]
        );
        assert_eq!(
            limited.iter().map(|entry| entry.id).collect::<Vec<_>>(),
            [3, 2]
        );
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
