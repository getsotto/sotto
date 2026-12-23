//! Project-shared, secret-free declarations for named agent tasks.
//!
//! This module only parses and validates declarations. It never resolves secrets or starts a
//! process; later approval and execution layers consume the validated task representation.

use std::collections::{BTreeMap, HashSet};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::agent_ephemeral::is_managed_name;
use crate::config::Config;
use crate::error::{Error, Result};

pub const TASKS_FILE: &str = "sotto.tasks.toml";
pub const TASKS_VERSION: u32 = 2;
pub(crate) const CREDENTIAL_ENVIRONMENT: [&str; 3] =
    ["SOTTO_TOKEN", "SOTTO_PASSWORD", "SOTTO_SECRET_KEY"];

const LEGACY_TASKS_VERSION: u32 = 1;
const MAX_TASKS: usize = 128;
const MAX_ENVIRONMENTS_PER_TASK: usize = 64;
const MAX_SECRETS_PER_TASK: usize = 128;
const MAX_ARGUMENTS: usize = 128;
const MAX_TEXT_LENGTH: usize = 4096;
const MAX_TASK_NAME_LENGTH: usize = 64;
const MAX_DESCRIPTION_LENGTH: usize = 256;
pub const DEFAULT_TASK_TIMEOUT_SECONDS: u64 = 600;
pub const MAX_TASK_TIMEOUT_SECONDS: u64 = 3600;

/// A validated manifest stored at the Sotto project root.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TaskManifest {
    version: u32,
    tasks: Vec<TaskDeclaration>,
}

/// The approval policy declared for a task.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ApprovalMode {
    #[default]
    Persistent,
    Once,
    Session,
    AlwaysAsk,
}

impl ApprovalMode {
    /// The spelling used in task manifests.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Persistent => "persistent",
            Self::Once => "once",
            Self::Session => "session",
            Self::AlwaysAsk => "always-ask",
        }
    }

    fn is_persistent(&self) -> bool {
        matches!(self, Self::Persistent)
    }
}

/// One fixed executable and argument vector that a developer may later approve.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TaskDeclaration {
    name: String,
    description: String,
    executable: String,
    args: Vec<String>,
    environments: Vec<String>,
    working_directory: Option<String>,
    timeout_seconds: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    permissions: Option<TaskPermissions>,
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<TaskResult>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct TaskPermissions {
    secrets: Vec<String>,
    #[serde(default)]
    inherit_environment: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    ephemeral_home: bool,
    // Omit the default to preserve fingerprints for existing v2 declarations.
    #[serde(default, skip_serializing_if = "ApprovalMode::is_persistent")]
    approval: ApprovalMode,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct TaskResult {
    format: TaskResultFormat,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
enum TaskResultFormat {
    TestSummary,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawTaskManifest {
    version: u32,
    #[serde(rename = "task")]
    tasks: Vec<RawTaskDeclaration>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawTaskDeclaration {
    name: String,
    description: String,
    executable: String,
    #[serde(default)]
    args: Vec<String>,
    environments: Vec<String>,
    #[serde(default)]
    working_directory: Option<String>,
    #[serde(default)]
    timeout_seconds: Option<u64>,
    permissions: Option<TaskPermissions>,
    result: Option<TaskResult>,
}

impl From<RawTaskManifest> for TaskManifest {
    fn from(raw: RawTaskManifest) -> Self {
        Self {
            version: raw.version,
            tasks: raw.tasks.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<RawTaskDeclaration> for TaskDeclaration {
    fn from(raw: RawTaskDeclaration) -> Self {
        Self {
            name: raw.name,
            description: raw.description,
            executable: raw.executable,
            args: raw.args,
            environments: raw.environments,
            working_directory: raw.working_directory,
            timeout_seconds: raw.timeout_seconds,
            permissions: raw.permissions,
            result: raw.result,
        }
    }
}

impl TaskManifest {
    /// Find the nearest Sotto project, then load its task manifest from that project root.
    pub fn discover(start: &Path) -> Result<(PathBuf, Self)> {
        let (_, project_root) = Config::discover(start)?;
        let manifest = Self::load_from(&project_root)?;
        Ok((project_root, manifest))
    }

    pub fn version(&self) -> u32 {
        self.version
    }

    pub fn tasks(&self) -> &[TaskDeclaration] {
        &self.tasks
    }

    /// Compare task declarations by name, reporting changed field paths without values.
    pub fn diff(&self, after: &Self) -> Vec<String> {
        let mut tasks = BTreeMap::new();
        for task in &self.tasks {
            tasks.entry(task.name()).or_insert((None, None)).0 = Some(task);
        }
        for task in &after.tasks {
            tasks.entry(task.name()).or_insert((None, None)).1 = Some(task);
        }

        let mut diff = Vec::new();
        for (name, (before, after)) in tasks {
            match (before, after) {
                (None, Some(_)) => diff.push(format!("added: {name}")),
                (Some(_), None) => diff.push(format!("removed: {name}")),
                (Some(before), Some(after)) => {
                    let fields = before.changed_fields(after);
                    if !fields.is_empty() {
                        diff.push(format!("changed: {name} ({})", fields.join(", ")));
                    }
                }
                (None, None) => unreachable!("each entry comes from at least one manifest"),
            }
        }
        diff
    }

    /// Load the task manifest and enforce any policy in the same project root.
    pub fn load_from(project_root: &Path) -> Result<Self> {
        let path = project_root.join(TASKS_FILE);
        let text = std::fs::read_to_string(&path).map_err(|error| match error.kind() {
            std::io::ErrorKind::NotFound => Error::NotFound(format!(
                "{} (create this file to declare agent tasks)",
                path.display()
            )),
            _ => Error::Io(format!("reading {}: {error}", path.display())),
        })?;

        let manifest = Self::parse(&path, &text)?;
        crate::agent_policy::enforce_project(&manifest, project_root)?;
        Ok(manifest)
    }

    /// Parse and validate TOML, including the file path in configuration errors.
    pub fn parse(path: &Path, text: &str) -> Result<Self> {
        let manifest = parse_manifest(path, text)?;
        manifest.validate().map_err(|error| match error {
            Error::Config(message) => Error::Config(format!("{}: {message}", path.display())),
            other => other,
        })?;
        Ok(manifest)
    }

    fn validate(&self) -> Result<()> {
        if !matches!(self.version, LEGACY_TASKS_VERSION | TASKS_VERSION) {
            return Err(Error::Config(format!(
                "unsupported task file version {}; this CLI supports versions {LEGACY_TASKS_VERSION} and {TASKS_VERSION}",
                self.version
            )));
        }
        if self.tasks.is_empty() {
            return Err(Error::Config("at least one task must be declared".into()));
        }
        if self.tasks.len() > MAX_TASKS {
            return Err(Error::Config(format!(
                "task file may declare at most {MAX_TASKS} tasks"
            )));
        }

        let mut task_names = HashSet::with_capacity(self.tasks.len());
        for (index, task) in self.tasks.iter().enumerate() {
            validate_task(task, index)?;
            if self.version == LEGACY_TASKS_VERSION && task.result.is_some() {
                return Err(task_error(
                    index,
                    "result",
                    "is only supported in version 2",
                ));
            }
            match (self.version, &task.permissions) {
                (LEGACY_TASKS_VERSION, Some(_)) => {
                    return Err(task_error(
                        index,
                        "permissions",
                        "is only supported in version 2",
                    ));
                }
                (TASKS_VERSION, None) => {
                    return Err(task_error(index, "permissions", "is required in version 2"));
                }
                (_, Some(permissions)) => validate_permissions(permissions, index)?,
                (_, None) => {}
            }
            if !task_names.insert(task.name.as_str()) {
                return Err(task_error(index, "name", "duplicates an earlier task name"));
            }
        }
        Ok(())
    }

    /// Fingerprint one named task together with the manifest schema version.
    pub fn fingerprint_for(&self, name: &str) -> Result<String> {
        let task = self
            .tasks
            .iter()
            .find(|task| task.name == name)
            .ok_or_else(|| Error::NotFound(format!("agent task `{name}`")))?;
        let canonical = serde_json::to_vec(&VersionedTask {
            version: self.version,
            task,
        })
        .map_err(|error| {
            Error::Config(format!("could not canonicalise task declaration: {error}"))
        })?;
        Ok(format!("{:x}", Sha256::digest(canonical)))
    }
}

impl TaskDeclaration {
    fn changed_fields(&self, after: &Self) -> Vec<&'static str> {
        let before_permissions = self.permissions.as_ref();
        let after_permissions = after.permissions.as_ref();
        [
            ("args", self.args != after.args),
            ("description", self.description != after.description),
            ("environments", self.environments != after.environments),
            ("executable", self.executable != after.executable),
            (
                "permissions.approval",
                before_permissions.map(|permissions| permissions.approval)
                    != after_permissions.map(|permissions| permissions.approval),
            ),
            (
                "permissions.ephemeral_home",
                before_permissions.map(|permissions| permissions.ephemeral_home)
                    != after_permissions.map(|permissions| permissions.ephemeral_home),
            ),
            (
                "permissions.inherit_environment",
                before_permissions.map(|permissions| permissions.inherit_environment)
                    != after_permissions.map(|permissions| permissions.inherit_environment),
            ),
            (
                "permissions.secrets",
                before_permissions.map(|permissions| &permissions.secrets)
                    != after_permissions.map(|permissions| &permissions.secrets),
            ),
            (
                "result.format",
                self.result.as_ref().map(|result| &result.format)
                    != after.result.as_ref().map(|result| &result.format),
            ),
            (
                "timeout_seconds",
                self.timeout_seconds != after.timeout_seconds,
            ),
            (
                "working_directory",
                self.working_directory != after.working_directory,
            ),
        ]
        .into_iter()
        .filter_map(|(field, changed)| changed.then_some(field))
        .collect()
    }

    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn description(&self) -> &str {
        &self.description
    }
    pub fn executable(&self) -> &str {
        &self.executable
    }
    pub fn args(&self) -> &[String] {
        &self.args
    }
    pub fn environments(&self) -> &[String] {
        &self.environments
    }
    pub fn timeout_seconds(&self) -> Option<u64> {
        self.timeout_seconds
    }
    pub fn working_directory_declaration(&self) -> Option<&str> {
        self.working_directory.as_deref()
    }

    /// The declared secret names. Version 1 tasks have no explicit selection.
    pub fn secret_names(&self) -> Option<&[String]> {
        self.permissions
            .as_ref()
            .map(|permissions| permissions.secrets.as_slice())
    }

    /// Whether the task inherits the parent environment.
    pub fn inherit_environment(&self) -> bool {
        self.permissions
            .as_ref()
            .is_none_or(|permissions| permissions.inherit_environment)
    }

    /// Whether each invocation uses a temporary home and private environment directories.
    pub fn ephemeral_home(&self) -> bool {
        self.permissions
            .as_ref()
            .is_some_and(|permissions| permissions.ephemeral_home)
    }

    /// The declared approval policy, which defaults to persistent.
    pub fn approval_mode(&self) -> ApprovalMode {
        self.permissions
            .as_ref()
            .map(|permissions| permissions.approval)
            .unwrap_or_default()
    }

    /// Whether the task declares a test summary result.
    pub fn test_summary(&self) -> bool {
        matches!(
            self.result.as_ref().map(|result| &result.format),
            Some(TaskResultFormat::TestSummary)
        )
    }

    /// Resolve a declared executable path against the project root, or mark a bare name for
    /// lookup on `PATH` when the task is eventually launched.
    pub fn executable_target(&self, project_root: &Path) -> ExecutableTarget {
        let executable = Path::new(&self.executable);
        let is_bare_name = !executable.is_absolute()
            && executable.components().count() == 1
            && executable.file_name().is_some();

        if is_bare_name {
            ExecutableTarget::SearchPath(self.executable.clone())
        } else if executable.is_absolute() {
            ExecutableTarget::Path(executable.to_path_buf())
        } else {
            ExecutableTarget::Path(project_root.join(executable))
        }
    }

    /// Resolve the declared working directory against the project root without shell or
    /// environment-variable expansion. The default is the project root.
    pub fn working_directory(&self, project_root: &Path) -> PathBuf {
        match &self.working_directory {
            Some(directory) => {
                let path = Path::new(directory);
                if path.is_absolute() {
                    path.to_path_buf()
                } else {
                    project_root.join(path)
                }
            }
            None => project_root.to_path_buf(),
        }
    }

    /// Resolve the declared executable to the concrete file that would be launched.
    pub fn resolve_executable(&self, project_root: &Path) -> Result<PathBuf> {
        match self.executable_target(project_root) {
            ExecutableTarget::Path(path) => canonical_executable(&path),
            ExecutableTarget::SearchPath(name) => {
                let search_path = env::var_os("PATH").ok_or_else(|| {
                    Error::NotFound(format!(
                        "task executable {name:?} cannot be resolved without PATH"
                    ))
                })?;
                self.resolve_executable_with_path(project_root, &name, &search_path)
            }
        }
    }

    fn resolve_executable_with_path(
        &self,
        project_root: &Path,
        name: &str,
        search_path: &std::ffi::OsStr,
    ) -> Result<PathBuf> {
        let working_directory = self.working_directory(project_root);
        for directory in env::split_paths(search_path) {
            let directory = if directory.as_os_str().is_empty() {
                working_directory.clone()
            } else if directory.is_absolute() {
                directory
            } else {
                working_directory.join(directory)
            };
            for candidate in executable_candidates(&directory, name) {
                if let Ok(resolved) = canonical_executable(&candidate) {
                    return Ok(resolved);
                }
            }
        }
        Err(Error::NotFound(format!(
            "task executable {name:?} could not be resolved on PATH"
        )))
    }
}

fn canonical_executable(path: &Path) -> Result<PathBuf> {
    let resolved = fs::canonicalize(path)
        .map_err(|_| Error::NotFound(format!("task executable {:?} was not found", path)))?;
    let metadata = fs::metadata(&resolved)
        .map_err(|_| Error::NotFound(format!("task executable {:?} was not found", path)))?;
    if !metadata.is_file() || !is_executable(&metadata) {
        return Err(Error::NotFound(format!(
            "task executable {:?} is not an executable file",
            path
        )));
    }
    Ok(resolved)
}

#[cfg(unix)]
fn is_executable(metadata: &fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    metadata.permissions().mode() & 0o111 != 0
}

#[cfg(not(unix))]
fn is_executable(_: &fs::Metadata) -> bool {
    true
}

fn executable_candidates(directory: &Path, name: &str) -> Vec<PathBuf> {
    let base = directory.join(name);
    #[cfg(windows)]
    {
        if base.extension().is_some() {
            return vec![base];
        }
        let extensions = env::var_os("PATHEXT").unwrap_or_else(|| ".COM;.EXE;.BAT;.CMD".into());
        return std::env::split_paths(&extensions)
            .map(|extension| {
                let suffix = extension.to_string_lossy();
                PathBuf::from(format!("{}{}", base.display(), suffix))
            })
            .collect();
    }
    #[cfg(not(windows))]
    vec![base]
}

fn parse_manifest(path: &Path, text: &str) -> Result<TaskManifest> {
    let raw: RawTaskManifest = toml::from_str(text).map_err(|error| {
        let offset = error.span().map_or(0, |span| span.start.min(text.len()));
        let mut boundary = offset;
        while !text.is_char_boundary(boundary) {
            boundary -= 1;
        }
        let prefix = &text[..boundary];
        let line = prefix.bytes().filter(|byte| *byte == b'\n').count() + 1;
        let column = prefix
            .rsplit('\n')
            .next()
            .unwrap_or_default()
            .chars()
            .count()
            + 1;
        Error::Config(format!(
            "{}:{line}:{column}: invalid task TOML syntax or value",
            path.display()
        ))
    })?;
    Ok(raw.into())
}

#[derive(Serialize)]
struct VersionedTask<'a> {
    version: u32,
    task: &'a TaskDeclaration,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExecutableTarget {
    /// Resolve this executable name using the process `PATH` when launching.
    SearchPath(String),
    /// Launch this path directly.
    Path(PathBuf),
}

fn validate_task(task: &TaskDeclaration, index: usize) -> Result<()> {
    if task.name.is_empty()
        || task.name.len() > MAX_TASK_NAME_LENGTH
        || !task.name.is_ascii()
        || !task.name.as_bytes()[0].is_ascii_lowercase()
            && !task.name.as_bytes()[0].is_ascii_digit()
        || !task
            .name
            .as_bytes()
            .last()
            .is_some_and(u8::is_ascii_alphanumeric)
        || !task.name.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-' || byte == b'_'
        })
    {
        return Err(task_error(
            index,
            "name",
            "must be 1-64 lowercase ASCII letters, digits, hyphens or underscores, starting and ending with a letter or digit",
        ));
    }
    if task.description.trim().is_empty()
        || task.description.chars().count() > MAX_DESCRIPTION_LENGTH
        || task.description.chars().any(char::is_control)
    {
        return Err(task_error(
            index,
            "description",
            "must be non-empty, at most 256 characters and contain no control characters",
        ));
    }
    validate_text_field(&task.executable, index, "executable", false)?;
    if task.args.len() > MAX_ARGUMENTS {
        return Err(task_error(
            index,
            "args",
            "may contain at most 128 arguments",
        ));
    }
    for argument in &task.args {
        validate_text_field(argument, index, "args", true)?;
    }
    if task.environments.is_empty() {
        return Err(task_error(
            index,
            "environments",
            "must list at least one Sotto environment",
        ));
    }
    if task.environments.len() > MAX_ENVIRONMENTS_PER_TASK {
        return Err(task_error(
            index,
            "environments",
            "may list at most 64 environments",
        ));
    }
    let mut environments = HashSet::with_capacity(task.environments.len());
    for environment in &task.environments {
        if environment.is_empty()
            || environment.len() > MAX_TEXT_LENGTH
            || environment.contains('\0')
        {
            return Err(task_error(
                index,
                "environments",
                "each environment name must be non-empty, at most 4096 bytes and contain no NUL character",
            ));
        }
        if !environments.insert(environment.as_str()) {
            return Err(task_error(
                index,
                "environments",
                "contains a duplicate environment name",
            ));
        }
    }
    if let Some(directory) = &task.working_directory {
        validate_text_field(directory, index, "working_directory", false)?;
    }
    if task.timeout_seconds == Some(0) {
        return Err(task_error(
            index,
            "timeout_seconds",
            "must be greater than zero when specified",
        ));
    }
    if task
        .timeout_seconds
        .is_some_and(|seconds| seconds > MAX_TASK_TIMEOUT_SECONDS)
    {
        return Err(task_error(
            index,
            "timeout_seconds",
            "must not exceed 3600 seconds",
        ));
    }
    Ok(())
}

fn validate_permissions(permissions: &TaskPermissions, index: usize) -> Result<()> {
    if permissions.ephemeral_home && permissions.inherit_environment {
        return Err(task_error(
            index,
            "permissions.ephemeral_home",
            "requires inherit_environment = false",
        ));
    }
    let field = "permissions.secrets";
    if permissions.secrets.len() > MAX_SECRETS_PER_TASK {
        return Err(task_error(
            index,
            field,
            &format!("may list at most {MAX_SECRETS_PER_TASK} secret names"),
        ));
    }
    let mut names = HashSet::with_capacity(permissions.secrets.len());
    for name in &permissions.secrets {
        if name.len() > MAX_TEXT_LENGTH {
            return Err(task_error(
                index,
                field,
                &format!("each secret name must be at most {MAX_TEXT_LENGTH} bytes"),
            ));
        }
        let mut bytes = name.bytes();
        if !bytes
            .next()
            .is_some_and(|byte| byte.is_ascii_alphabetic() || byte == b'_')
            || !bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        {
            return Err(task_error(
                index,
                field,
                "each secret name must match [A-Za-z_][A-Za-z0-9_]*",
            ));
        }
        if permissions.ephemeral_home && is_managed_name(name) {
            return Err(task_error(
                index,
                field,
                "contains an environment name managed by ephemeral_home",
            ));
        }
        if CREDENTIAL_ENVIRONMENT
            .iter()
            .any(|credential| name.eq_ignore_ascii_case(credential))
        {
            return Err(task_error(
                index,
                field,
                "contains a reserved Sotto credential name",
            ));
        }
        if !names.insert(name.to_ascii_lowercase()) {
            return Err(task_error(
                index,
                field,
                "contains a case-insensitive duplicate secret name",
            ));
        }
    }
    Ok(())
}

fn validate_text_field(value: &str, index: usize, field: &str, allow_empty: bool) -> Result<()> {
    if (!allow_empty && value.trim().is_empty())
        || value.len() > MAX_TEXT_LENGTH
        || value.contains('\0')
    {
        let requirement = if allow_empty {
            "must be at most 4096 bytes and contain no NUL character"
        } else {
            "must be non-empty, at most 4096 bytes and contain no NUL character"
        };
        return Err(task_error(index, field, requirement));
    }
    Ok(())
}

fn task_error(index: usize, field: &str, message: &str) -> Error {
    Error::Config(format!("task {} field `{field}` {message}", index + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    const VALID: &str = r#"
version = 1

[[task]]
name = "test"
description = "Run the test suite"
executable = "cargo"
args = ["test"]
environments = ["dev"]
"#;

    fn v2_manifest(permissions: &str) -> String {
        format!(
            "{}\n[task.permissions]\n{permissions}",
            VALID.replace("version = 1", "version = 2")
        )
    }

    #[test]
    fn parses_a_valid_task_manifest() {
        let manifest = TaskManifest::parse(Path::new("sotto.tasks.toml"), VALID).unwrap();

        assert_eq!(manifest.version(), 1);
        assert_eq!(manifest.tasks.len(), 1);
        assert_eq!(manifest.tasks[0].name, "test");
        assert_eq!(manifest.tasks[0].executable, "cargo");
        assert_eq!(manifest.tasks[0].args, ["test"]);
        assert_eq!(manifest.tasks[0].environments, ["dev"]);
        assert_eq!(manifest.tasks[0].secret_names(), None);
        assert!(manifest.tasks[0].inherit_environment());
        assert!(!manifest.tasks[0].ephemeral_home());
        assert_eq!(manifest.tasks[0].approval_mode(), ApprovalMode::Persistent);
        assert_eq!(
            manifest.fingerprint_for("test").unwrap(),
            "6e83ab485a3e37665bd67eb95b78eae39a470c8d9af3c16006853197b12cbfd9"
        );
    }

    #[test]
    fn test_summary_is_optional_in_v2_and_rejected_in_v1() {
        let path = Path::new("tasks.toml");
        let result = "\n[task.result]\nformat = \"test-summary\"";
        let v1 = TaskManifest::parse(path, VALID).unwrap();
        assert!(!v1.tasks()[0].test_summary());
        let error = TaskManifest::parse(path, &format!("{VALID}{result}")).unwrap_err();
        assert!(error.to_string().contains("is only supported in version 2"));

        let v2 = v2_manifest(r#"secrets = ["API_KEY"]"#);
        let plain = TaskManifest::parse(path, &v2).unwrap();
        let summary = TaskManifest::parse(path, &format!("{v2}{result}")).unwrap();
        assert!(!plain.tasks()[0].test_summary());
        assert!(summary.tasks()[0].test_summary());
        assert_eq!(
            plain.fingerprint_for("test").unwrap(),
            "e28f6c2727c72825fdfeeabf0e098ccde6b96b96571b1276a64e5b347e83a24f"
        );
        assert_ne!(
            plain.fingerprint_for("test").unwrap(),
            summary.fingerprint_for("test").unwrap()
        );
    }

    #[test]
    fn rejects_unknown_result_keys_and_formats_and_requires_a_format() {
        let path = Path::new("tasks.toml");
        let v2 = v2_manifest("secrets = []");
        for result in [
            "",
            r#"format = "json""#,
            "format = true",
            "format = \"test-summary\"\nextra = true",
        ] {
            assert!(TaskManifest::parse(path, &format!("{v2}\n[task.result]\n{result}")).is_err());
        }
    }

    #[test]
    fn rejects_unsupported_versions_and_unknown_fields() {
        let unsupported = VALID.replace("version = 1", "version = 3");
        let error = TaskManifest::parse(Path::new("tasks.toml"), &unsupported).unwrap_err();
        assert!(error
            .to_string()
            .contains("unsupported task file version 3"));

        let unknown_field = VALID.replace("description =", "unexpected = true\ndescription =");
        assert!(TaskManifest::parse(Path::new("tasks.toml"), &unknown_field).is_err());
    }

    #[test]
    fn v2_permissions_allow_an_empty_selection_and_default_to_no_inheritance() {
        let path = Path::new("tasks.toml");
        let manifest = TaskManifest::parse(path, &v2_manifest("secrets = []")).unwrap();
        assert_eq!(manifest.version(), 2);
        let task = &manifest.tasks()[0];
        assert!(task.secret_names().unwrap().is_empty());
        assert!(!task.inherit_environment());

        let explicit = v2_manifest(
            r#"secrets = ["_Token1", "API_KEY", "SOTTO_TOKEN_EXTRA"]
inherit_environment = true"#,
        );
        let manifest = TaskManifest::parse(path, &explicit).unwrap();
        let task = &manifest.tasks()[0];
        assert_eq!(
            task.secret_names().unwrap(),
            ["_Token1", "API_KEY", "SOTTO_TOKEN_EXTRA"]
        );
        assert!(task.inherit_environment());
    }

    #[test]
    fn requires_v2_permissions_and_rejects_v1_permissions() {
        let path = Path::new("tasks.toml");
        let missing = VALID.replace("version = 1", "version = 2");
        let error = TaskManifest::parse(path, &missing).unwrap_err();
        assert!(error.to_string().contains("permissions` is required"));
        assert!(TaskManifest::parse(path, &v2_manifest("inherit_environment = false")).is_err());

        let legacy = format!("{VALID}\n[task.permissions]\nsecrets = []");
        let error = TaskManifest::parse(path, &legacy).unwrap_err();
        assert!(error.to_string().contains("permissions` is only supported"));
    }

    #[test]
    fn rejects_invalid_permission_values_and_unknown_fields_without_echoing_names() {
        let path = Path::new("tasks.toml");
        for permissions in [
            r#"secrets = [""]"#,
            r#"secrets = ["9PrivateCanary"]"#,
            r#"secrets = ["PrivateCanary-name"]"#,
            r#"secrets = ["PrivateCanaryé"]"#,
            r#"secrets = ["PrivateCanary", "PRIVATECANARY"]"#,
            r#"secrets = ["PrivateCanary", 1]"#,
            "secrets = []\ninherit_environment = \"PrivateCanary\"",
            "secrets = []\nPrivateCanary = true",
        ] {
            let error = TaskManifest::parse(path, &v2_manifest(permissions)).unwrap_err();
            let message = error.to_string().to_ascii_lowercase();
            assert!(message.contains("tasks.toml:"), "{message}");
            assert!(!message.contains("privatecanary"), "{message}");
        }

        let approval = v2_manifest("secrets = []").replace(
            "environments =",
            "approval = \"PrivateCanary\"\nenvironments =",
        );
        let error = TaskManifest::parse(path, &approval).unwrap_err();
        assert!(!error.to_string().contains("PrivateCanary"));
    }

    #[test]
    fn rejects_invalid_approval_modes_without_echoing_values() {
        let path = Path::new("tasks.toml");
        for value in [
            r#""PrivateCanary""#,
            r#""always_ask""#,
            r#""Persistent""#,
            "true",
        ] {
            let declaration = v2_manifest(&format!("secrets = []\napproval = {value}"));
            let error = TaskManifest::parse(path, &declaration).unwrap_err();
            let message = error.to_string();
            assert!(message.contains("tasks.toml:"), "{message}");
            assert!(!message.contains(value.trim_matches('"')), "{message}");
        }
    }

    #[test]
    fn persistent_approval_preserves_the_v2_fingerprint() {
        let path = Path::new("tasks.toml");
        const PHASE_3_FINGERPRINT: &str =
            "e28f6c2727c72825fdfeeabf0e098ccde6b96b96571b1276a64e5b347e83a24f";
        for permissions in [
            r#"secrets = ["API_KEY"]"#,
            "secrets = [\"API_KEY\"]\napproval = \"persistent\"",
            "secrets = [\"API_KEY\"]\nephemeral_home = false",
        ] {
            let manifest = TaskManifest::parse(path, &v2_manifest(permissions)).unwrap();
            assert_eq!(
                manifest.tasks()[0].approval_mode(),
                ApprovalMode::Persistent
            );
            assert_eq!(
                manifest.fingerprint_for("test").unwrap(),
                PHASE_3_FINGERPRINT
            );
        }
    }

    #[test]
    fn ephemeral_home_changes_the_approval_fingerprint_only_when_enabled() {
        let path = Path::new("tasks.toml");
        let parse = |permissions| TaskManifest::parse(path, &v2_manifest(permissions)).unwrap();
        let default = parse("secrets = []");
        let disabled = parse("secrets = []\nephemeral_home = false");
        let enabled = parse("secrets = []\nephemeral_home = true");

        assert!(!default.tasks()[0].ephemeral_home());
        assert!(!disabled.tasks()[0].ephemeral_home());
        assert!(enabled.tasks()[0].ephemeral_home());
        assert_eq!(
            default.fingerprint_for("test").unwrap(),
            disabled.fingerprint_for("test").unwrap()
        );
        assert_ne!(
            default.fingerprint_for("test").unwrap(),
            enabled.fingerprint_for("test").unwrap()
        );
    }

    #[test]
    fn ephemeral_home_rejects_environment_inheritance() {
        let manifest =
            v2_manifest("secrets = []\nephemeral_home = true\ninherit_environment = true");
        let error = TaskManifest::parse(Path::new("tasks.toml"), &manifest).unwrap_err();
        assert!(error
            .to_string()
            .contains("requires inherit_environment = false"));
    }

    #[test]
    fn ephemeral_home_reserves_managed_secret_names_case_insensitively() {
        let path = Path::new("tasks.toml");
        for name in [
            "hOmE",
            "userprofile",
            "tmpdir",
            "temp",
            "tmp",
            "appdata",
            "localappdata",
            "xdg_cache_home",
            "xdg_config_home",
            "xdg_data_home",
            "xdg_state_home",
            "xdg_runtime_dir",
        ] {
            let permissions = format!("secrets = [{name:?}]");
            assert!(TaskManifest::parse(path, &v2_manifest(&permissions)).is_ok());
            let enabled = format!("{permissions}\nephemeral_home = true");
            let error = TaskManifest::parse(path, &v2_manifest(&enabled)).unwrap_err();
            assert!(
                error.to_string().contains("managed by ephemeral_home"),
                "{name}"
            );
        }
    }

    #[test]
    fn non_persistent_approval_modes_have_distinct_fingerprints() {
        let path = Path::new("tasks.toml");
        let default = TaskManifest::parse(path, &v2_manifest("secrets = []")).unwrap();
        let mut fingerprints = HashSet::from([default.fingerprint_for("test").unwrap()]);
        for (spelling, mode) in [
            ("once", ApprovalMode::Once),
            ("session", ApprovalMode::Session),
            ("always-ask", ApprovalMode::AlwaysAsk),
        ] {
            let declaration = v2_manifest(&format!("secrets = []\napproval = {spelling:?}"));
            let manifest = TaskManifest::parse(path, &declaration).unwrap();
            assert_eq!(manifest.tasks()[0].approval_mode(), mode);
            assert_eq!(mode.as_str(), spelling);
            assert_eq!(serde_json::to_value(mode).unwrap(), spelling);
            assert!(fingerprints.insert(manifest.fingerprint_for("test").unwrap()));
        }
        assert_eq!(ApprovalMode::Persistent.as_str(), "persistent");
    }

    #[test]
    fn rejects_reserved_credentials_regardless_of_case_without_echoing_names() {
        let path = Path::new("tasks.toml");
        for name in ["sotto_token", "SoTtO_PaSsWoRd", "sotto_SECRET_KEY"] {
            let declaration = v2_manifest(&format!("secrets = [{name:?}]"));
            let message = TaskManifest::parse(path, &declaration)
                .unwrap_err()
                .to_string();
            assert!(
                message.contains("reserved Sotto credential name"),
                "{message}"
            );
            assert!(
                !message
                    .to_ascii_lowercase()
                    .contains(&name.to_ascii_lowercase()),
                "{message}"
            );
        }
    }

    #[test]
    fn bounds_secret_name_length_without_echoing_the_name() {
        let path = Path::new("tasks.toml");
        let prefix = "PRIVATE_CANARY";
        let max_length = format!("{prefix}{}", "A".repeat(MAX_TEXT_LENGTH - prefix.len()));
        let declaration = v2_manifest(&format!("secrets = [{max_length:?}]"));
        assert!(TaskManifest::parse(path, &declaration).is_ok());

        let overlong = v2_manifest(&format!("secrets = [\"{max_length}A\"]"));
        let message = TaskManifest::parse(path, &overlong)
            .unwrap_err()
            .to_string();
        assert!(
            message.contains(&format!("at most {MAX_TEXT_LENGTH} bytes")),
            "{message}"
        );
        assert!(!message.contains(prefix), "{message}");
    }

    #[test]
    fn bounds_the_number_of_secrets_per_task() {
        let path = Path::new("tasks.toml");
        let mut names: Vec<_> = (0..MAX_SECRETS_PER_TASK)
            .map(|index| format!("KEY_{index}"))
            .collect();
        let declaration = v2_manifest(&format!("secrets = {names:?}"));
        let manifest = TaskManifest::parse(path, &declaration).unwrap();
        assert_eq!(
            manifest.tasks()[0].secret_names().unwrap().len(),
            MAX_SECRETS_PER_TASK
        );

        names.push("PRIVATE_CANARY".into());
        let declaration = v2_manifest(&format!("secrets = {names:?}"));
        let message = TaskManifest::parse(path, &declaration)
            .unwrap_err()
            .to_string();
        assert!(message.contains("may list at most"), "{message}");
        assert!(!message.contains("PRIVATE_CANARY"), "{message}");
    }

    #[test]
    fn v2_fingerprint_tracks_permissions_and_normalises_the_inheritance_default() {
        let path = Path::new("tasks.toml");
        let fingerprint = |permissions| {
            TaskManifest::parse(path, &v2_manifest(permissions))
                .unwrap()
                .fingerprint_for("test")
                .unwrap()
        };
        let default = fingerprint(r#"secrets = ["API_KEY"]"#);
        assert_eq!(
            default,
            fingerprint("secrets = [\"API_KEY\"]\ninherit_environment = false")
        );
        assert_ne!(default, fingerprint("secrets = []"));
        assert_ne!(
            default,
            fingerprint("secrets = [\"API_KEY\"]\ninherit_environment = true")
        );
    }

    #[test]
    fn rejects_duplicate_tasks_and_duplicate_environments() {
        let duplicate_task = format!(
            "{VALID}\n\n[[task]]\nname = \"test\"\ndescription = \"Another test\"\nexecutable = \"cargo\"\nargs = []\nenvironments = [\"stage\"]\n"
        );
        assert!(TaskManifest::parse(Path::new("tasks.toml"), &duplicate_task).is_err());

        let duplicate_environment = VALID.replace("[\"dev\"]", "[\"dev\", \"dev\"]");
        assert!(TaskManifest::parse(Path::new("tasks.toml"), &duplicate_environment).is_err());
    }

    #[test]
    fn rejects_invalid_names_empty_environments_and_zero_timeout() {
        for invalid in [
            VALID.replace("name = \"test\"", "name = \"Bad Name\""),
            VALID.replace("environments = [\"dev\"]", "environments = []"),
            VALID.replace("environments = [\"dev\"]", "environments = [\"\"]"),
            VALID.replace(
                "environments = [\"dev\"]",
                "environments = [\"dev\"]\ntimeout_seconds = 0",
            ),
        ] {
            assert!(TaskManifest::parse(Path::new("tasks.toml"), &invalid).is_err());
        }
    }

    #[test]
    fn preserves_existing_environment_names_without_imposing_a_new_grammar() {
        for environment in ["prod/eu", "Production US", "..", "Upper", "-prod", "prod_"] {
            let declaration = VALID.replace("[\"dev\"]", &format!("[\"{environment}\"]"));
            let manifest = TaskManifest::parse(Path::new("tasks.toml"), &declaration).unwrap();
            assert_eq!(manifest.tasks()[0].environments(), [environment]);
        }
    }

    #[test]
    fn parse_errors_report_location_without_echoing_source_text() {
        for sensitive in [
            "version = 1\n\n[[task]]\nname = \"test\"\ndescription = \"do_not_echo_this_secret\n",
            "version = \"do_not_echo_this_secret\"\n",
        ] {
            let error = TaskManifest::parse(Path::new("tasks.toml"), sensitive).unwrap_err();
            let message = error.to_string();

            assert!(message.contains("tasks.toml:"), "{message}");
            assert!(!message.contains("do_not_echo_this_secret"), "{message}");
        }
    }

    #[test]
    fn task_fingerprint_ignores_toml_formatting_but_tracks_execution_changes() {
        let original = TaskManifest::parse(Path::new("tasks.toml"), VALID).unwrap();
        let reformatted = TaskManifest::parse(
            Path::new("other.toml"),
            &VALID.replace("args = [\"test\"]", "args=[\"test\"] # formatting only"),
        )
        .unwrap();
        assert_eq!(
            original.fingerprint_for("test").unwrap(),
            reformatted.fingerprint_for("test").unwrap()
        );

        let changed = TaskManifest::parse(
            Path::new("tasks.toml"),
            &VALID.replace("args = [\"test\"]", "args = [\"test\", \"--all\"]"),
        )
        .unwrap();
        assert_ne!(
            original.fingerprint_for("test").unwrap(),
            changed.fingerprint_for("test").unwrap()
        );
    }

    #[test]
    fn resolves_bare_executables_and_project_relative_paths_consistently() {
        let manifest = TaskManifest::parse(
            Path::new("tasks.toml"),
            &VALID.replace(
                "args = [\"test\"]",
                "args = [\"test\"]\nworking_directory = \"packages/api\"",
            ),
        )
        .unwrap();
        let root = Path::new("/work/project");
        let task = &manifest.tasks[0];

        assert_eq!(
            task.executable_target(root),
            ExecutableTarget::SearchPath("cargo".into())
        );
        assert_eq!(task.working_directory(root), root.join("packages/api"));

        let relative_executable = TaskManifest::parse(
            Path::new("tasks.toml"),
            &VALID.replace("executable = \"cargo\"", "executable = \"scripts/test.sh\""),
        )
        .unwrap();
        assert_eq!(
            relative_executable.tasks[0].executable_target(root),
            ExecutableTarget::Path(root.join("scripts/test.sh"))
        );
    }

    #[cfg(unix)]
    #[test]
    fn resolves_a_bare_executable_to_the_concrete_path_on_path() {
        use std::os::unix::fs::PermissionsExt;

        let temp = tempfile::tempdir().unwrap();
        let project_root = temp.path().join("project");
        let binaries = temp.path().join("bin");
        std::fs::create_dir_all(&project_root).unwrap();
        std::fs::create_dir_all(&binaries).unwrap();
        let executable = binaries.join("fixture-tool");
        std::fs::write(&executable, "#!/bin/sh\nexit 0\n").unwrap();
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700)).unwrap();
        let manifest = TaskManifest::parse(
            Path::new("sotto.tasks.toml"),
            &VALID.replace("cargo", "fixture-tool"),
        )
        .unwrap();
        let task = &manifest.tasks()[0];

        let resolved = task
            .resolve_executable_with_path(&project_root, "fixture-tool", binaries.as_os_str())
            .unwrap();

        assert_eq!(resolved, std::fs::canonicalize(executable).unwrap());
    }

    #[test]
    fn discovers_task_file_at_the_nearest_project_root() {
        let temp = tempfile::tempdir().unwrap();
        let project = temp.path().join("project");
        let nested = project.join("src/nested");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::write(
            project.join(crate::config::CONFIG_FILE),
            "project_id = \"11111111-1111-1111-1111-111111111111\"\nproject = \"example\"\nenvironment = \"dev\"\n",
        )
        .unwrap();
        std::fs::write(project.join(TASKS_FILE), VALID).unwrap();

        let (root, manifest) = TaskManifest::discover(&nested).unwrap();
        assert_eq!(root, project);
        assert_eq!(manifest.tasks[0].name, "test");
    }

    #[test]
    fn rejects_task_timeouts_above_the_execution_limit() {
        let too_long = VALID.replace(
            "environments = [\"dev\"]",
            "environments = [\"dev\"]\ntimeout_seconds = 3601",
        );
        assert!(TaskManifest::parse(Path::new("tasks.toml"), &too_long).is_err());
    }
}
