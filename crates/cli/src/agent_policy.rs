//! Static checks of project policy against declared agent tasks.

use std::{fs, path::Path};

use serde::{Deserialize, Serialize};

use crate::{
    agent_tasks::{
        ApprovalMode, TaskManifest, DEFAULT_TASK_TIMEOUT_SECONDS, MAX_TASK_TIMEOUT_SECONDS,
    },
    error::{Error, Result},
};

pub const POLICY_FILE: &str = "sotto.policy.toml";

const VERSION: u32 = 1;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Policy {
    version: u32,
    allowed_environments: Option<Vec<String>>,
    allowed_secrets: Option<Vec<String>>,
    allowed_approvals: Option<Vec<ApprovalMode>>,
    allow_inherit_environment: Option<bool>,
    max_timeout_seconds: Option<u64>,
    require_ephemeral_home: Option<bool>,
}

#[derive(Debug, Serialize)]
pub struct PolicyReport {
    version: u32,
    pub passed: bool,
    pub violations: Vec<Violation>,
}

#[derive(Debug, Serialize)]
pub struct Violation {
    pub task: String,
    pub rule: &'static str,
}

/// Reads the required policy file and checks every task in manifest order.
pub fn check(manifest: &TaskManifest, path: &Path) -> Result<PolicyReport> {
    check_if_present(manifest, path)?
        .ok_or_else(|| Error::Config("missing required policy file".into()))
}

/// Only an absent policy opts a checkout out. A malformed or inaccessible file blocks use.
pub(crate) fn enforce_project(manifest: &TaskManifest, root: &Path) -> Result<()> {
    // This diagnostic can reach MCP clients scoped to a subset of the tasks.
    if check_if_present(manifest, &root.join(POLICY_FILE))?.is_some_and(|report| !report.passed) {
        return Err(Error::Config(
            "task manifest violates project policy. Run `sotto task policy` locally for details"
                .into(),
        ));
    }
    Ok(())
}

fn check_if_present(manifest: &TaskManifest, path: &Path) -> Result<Option<PolicyReport>> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(Error::Config("could not inspect policy file".into())),
    };
    if !metadata.is_file() {
        return Err(Error::Config("policy must be a regular file".into()));
    }

    let source = fs::read_to_string(path)
        .map_err(|_| Error::Config("could not read required policy file".into()))?;
    let policy: Policy = toml::from_str(&source)
        .map_err(|_| Error::Config("invalid policy TOML syntax or value".into()))?;

    if policy.version != VERSION {
        return Err(Error::Config("unsupported policy version".into()));
    }
    if policy.allowed_environments.is_none()
        && policy.allowed_secrets.is_none()
        && policy.allowed_approvals.is_none()
        && policy.allow_inherit_environment.is_none()
        && policy.max_timeout_seconds.is_none()
        && policy.require_ephemeral_home.is_none()
    {
        return Err(Error::Config(
            "policy must specify at least one rule".into(),
        ));
    }
    if policy
        .max_timeout_seconds
        .is_some_and(|max| !(1..=MAX_TASK_TIMEOUT_SECONDS).contains(&max))
    {
        return Err(Error::Config(
            "policy max_timeout_seconds must be in 1..=3600".into(),
        ));
    }

    let mut violations = Vec::new();
    for task in manifest.tasks() {
        let checks = [
            (
                "allowed_environments",
                policy.allowed_environments.as_ref().is_some_and(|allowed| {
                    task.environments()
                        .iter()
                        .any(|name| !allowed.contains(name))
                }),
            ),
            (
                "allowed_secrets",
                policy.allowed_secrets.as_ref().is_some_and(|allowed| {
                    task.secret_names()
                        .is_none_or(|names| names.iter().any(|name| !allowed.contains(name)))
                }),
            ),
            (
                "allowed_approvals",
                policy
                    .allowed_approvals
                    .as_ref()
                    .is_some_and(|allowed| !allowed.contains(&task.approval_mode())),
            ),
            (
                "allow_inherit_environment",
                policy.allow_inherit_environment == Some(false) && task.inherit_environment(),
            ),
            (
                "max_timeout_seconds",
                policy.max_timeout_seconds.is_some_and(|max| {
                    task.timeout_seconds()
                        .unwrap_or(DEFAULT_TASK_TIMEOUT_SECONDS)
                        > max
                }),
            ),
            (
                "require_ephemeral_home",
                policy.require_ephemeral_home == Some(true) && !task.ephemeral_home(),
            ),
        ];
        for (rule, violated) in checks {
            if violated {
                violations.push(Violation {
                    task: task.name().to_owned(),
                    rule,
                });
            }
        }
    }

    Ok(Some(PolicyReport {
        version: VERSION,
        passed: violations.is_empty(),
        violations,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const TASK: &str = r#"
[[task]]
name = "lint"
description = "Run lint"
executable = "private-command"
args = ["private-argument"]
environments = ["dev", "test"]
"#;

    fn manifest(version: u32, tasks: &str) -> TaskManifest {
        TaskManifest::parse(
            Path::new("sotto.tasks.toml"),
            &format!("version = {version}\n{tasks}"),
        )
        .unwrap()
    }

    fn check_source(manifest: &TaskManifest, source: &str) -> Result<PolicyReport> {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join(POLICY_FILE);
        fs::write(&path, source).unwrap();
        check(manifest, &path)
    }

    #[test]
    fn reports_violations_in_task_and_rule_order() {
        let tasks = format!("{TASK}{}", TASK.replace("lint\"", "build\""));
        let report = check_source(
            &manifest(1, &tasks),
            "version = 1\nallowed_environments = []\nallowed_secrets = ['API_KEY']\n\
             allowed_approvals = ['once']\nallow_inherit_environment = false\nmax_timeout_seconds = 599\n\
             require_ephemeral_home = true",
        )
        .unwrap();
        let violations = ["lint", "build"]
            .into_iter()
            .flat_map(|task| {
                [
                    "allowed_environments",
                    "allowed_secrets",
                    "allowed_approvals",
                    "allow_inherit_environment",
                    "max_timeout_seconds",
                    "require_ephemeral_home",
                ]
                .map(|rule| json!({"task": task, "rule": rule}))
            })
            .collect::<Vec<_>>();
        assert_eq!(
            serde_json::to_value(report).unwrap(),
            json!({"version": 1, "passed": false, "violations": violations})
        );
    }

    #[test]
    fn honours_v2_defaults_and_exact_secret_names() {
        let tasks = format!("{TASK}\n[task.permissions]\nsecrets = []");
        let empty = manifest(2, &tasks);
        let report = check_source(
            &empty,
            "version = 1\nallowed_environments = ['dev', 'test']\nallowed_secrets = []\n\
             allowed_approvals = ['persistent']\nallow_inherit_environment = false\nmax_timeout_seconds = 600",
        )
        .unwrap();
        assert_eq!(
            serde_json::to_value(report).unwrap(),
            json!({"version": 1, "passed": true, "violations": []})
        );

        let selected = manifest(2, &tasks.replace("[]", "['API_KEY']"));
        for (allowed, passed) in [("['API_KEY']", true), ("['api_key']", false), ("[]", false)] {
            let report = check_source(
                &selected,
                &format!("version = 1\nallowed_secrets = {allowed}"),
            )
            .unwrap();
            assert_eq!(report.passed, passed);
            if !passed {
                assert_eq!(
                    serde_json::to_value(report.violations).unwrap(),
                    json!([{"task": "lint", "rule": "allowed_secrets"}])
                );
            }
        }
    }

    #[test]
    fn requires_ephemeral_home_only_when_enabled() {
        let v2 = format!("{TASK}\n[task.permissions]\nsecrets = []");
        for (tasks, ephemeral_home) in [
            (manifest(1, TASK), false),
            (manifest(2, &v2), false),
            (manifest(2, &format!("{v2}\nephemeral_home = false")), false),
            (manifest(2, &format!("{v2}\nephemeral_home = true")), true),
        ] {
            for required in [false, true] {
                let report = check_source(
                    &tasks,
                    &format!("version = 1\nrequire_ephemeral_home = {required}"),
                )
                .unwrap();
                assert_eq!(report.passed, !required || ephemeral_home);
                let violations = if report.passed {
                    json!([])
                } else {
                    json!([{"task": "lint", "rule": "require_ephemeral_home"}])
                };
                assert_eq!(serde_json::to_value(report.violations).unwrap(), violations);
            }
        }
    }

    #[test]
    fn rejects_directory() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join(POLICY_FILE);
        fs::create_dir(&path).unwrap();
        assert!(check(&manifest(1, TASK), &path).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlink_to_valid_policy() {
        let directory = tempfile::tempdir().unwrap();
        let target = directory.path().join("valid.toml");
        fs::write(&target, "version = 1\nallow_inherit_environment = true").unwrap();
        let path = directory.path().join(POLICY_FILE);
        std::os::unix::fs::symlink(target, &path).unwrap();
        assert!(check(&manifest(1, TASK), &path).is_err());
    }

    #[test]
    fn rejects_missing_or_invalid_policy_without_echoing_input() {
        let manifest = manifest(1, TASK);
        let directory = tempfile::tempdir().unwrap();
        assert!(check(&manifest, &directory.path().join(POLICY_FILE)).is_err());
        for source in [
            "",
            "allowed_secrets = []",
            "version = 1",
            "version = 2\nallowed_secrets = []",
            "version = 'private-input'\nallowed_secrets = []",
            "version = 1\nprivate-input = true",
            "version = 1\nallowed_secrets = 'private-input'",
            "version = 1\nallowed_approvals = ['private-input']",
            "version = 1\nallow_inherit_environment = 'private-input'",
            "version = 1\nrequire_ephemeral_home = 'private-input'",
            "version = 1\nmax_timeout_seconds = 0",
            "version = 1\nmax_timeout_seconds = 3601",
        ] {
            let error = check_source(&manifest, source).unwrap_err().to_string();
            assert!(!error.contains("private-input"));
        }
    }
}
