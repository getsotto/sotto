//! Per-launch directories for tools that honour the standard environment variables.

use std::io::Write;
use std::path::Path;

use crate::agent_approvals::private_directory;
use crate::error::Result;
use tokio::process::Command;

const DIRECTORIES: &[(&str, &[&str])] = &[
    ("home", &["HOME", "USERPROFILE"]),
    ("tmp", &["TMPDIR", "TMP", "TEMP"]),
    ("config", &["XDG_CONFIG_HOME", "APPDATA"]),
    ("cache", &["XDG_CACHE_HOME"]),
    ("data", &["XDG_DATA_HOME", "LOCALAPPDATA"]),
    ("state", &["XDG_STATE_HOME"]),
    ("runtime", &["XDG_RUNTIME_DIR"]),
];

pub(crate) fn is_managed_name(name: &str) -> bool {
    DIRECTORIES
        .iter()
        .any(|(_, names)| names.iter().any(|key| name.eq_ignore_ascii_case(key)))
}

pub(crate) struct TaskHome(Option<tempfile::TempDir>);

impl TaskHome {
    pub(crate) fn prepare(command: &mut Command, _data_dir: &Path) -> Result<Self> {
        // Windows stores can be shared. Keep scratch files under the local user profile.
        #[cfg(not(windows))]
        let base = std::path::absolute(_data_dir)?;
        #[cfg(windows)]
        let base = std::env::var_os("LOCALAPPDATA")
            .map(std::path::PathBuf::from)
            .filter(|dir| dir.is_absolute())
            .ok_or_else(|| crate::error::Error::Io("local user profile unavailable".into()))?
            .join("sotto");
        let base = private_directory(&base, "task-homes")?;
        let root = tempfile::Builder::new().prefix("run-").tempdir_in(base)?;
        for (directory, keys) in DIRECTORIES {
            let path = private_directory(root.path(), directory)?;
            for key in *keys {
                command.env(key, &path);
            }
        }
        Ok(Self(Some(root)))
    }
}

impl Drop for TaskHome {
    fn drop(&mut self) {
        if let Some(root) = self.0.take() {
            if root.close().is_err() {
                let _ = writeln!(
                    std::io::stderr(),
                    "warning: could not fully remove the temporary task home"
                );
            }
        }
    }
}
