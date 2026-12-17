//! Global (secret-free) CLI config: the sync server URL.
//!
//! Resolved by precedence: an explicit `--server` override → the `SOTTO_SERVER` environment
//! variable → the saved `config.toml` → the hosted instance. `login --server <url>` persists it
//! for later commands. Machine mode deliberately skips the hosted fallback (see
//! [`explicit_server_url`]): CI must name its server rather than send a token to a default one.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};

const SERVER_ENV: &str = "SOTTO_SERVER";

/// The hosted Sotto instance, used when nothing else names a server. Self-hosters override via
/// `login --server <url>`, `SOTTO_SERVER`, or the saved config.
pub const DEFAULT_SERVER: &str = "https://getsotto.co.uk";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GlobalConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server_url: Option<String>,
    /// Origin of the web app, for building share links. Falls back to `server_url` when unset
    /// (same-origin deploy).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub web_url: Option<String>,
    /// Active CLI theme (e.g. "nord", "sordino", "terminal", "monochrome", "tokyo-night").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme: Option<String>,
    /// User id from the last successful `login`, so a surprising account change warns loudly
    /// (S-10). An opaque id, not a secret.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_user_id: Option<String>,
}

impl GlobalConfig {
    /// Load the config, or `None` if the file is absent (anything else is a real error).
    pub fn load_from(path: &Path) -> Result<Option<Self>> {
        match std::fs::read_to_string(path) {
            Ok(text) => toml::from_str(&text)
                .map(Some)
                .map_err(|e| Error::Config(format!("{}: {e}", path.display()))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(Error::Io(format!("reading {}: {e}", path.display()))),
        }
    }

    /// Hold this across a global settings read, modification and replacement.
    pub fn writer(path: &Path) -> Result<std::fs::File> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let lock = std::fs::File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path.with_extension("lock"))?;
        lock.lock()?;
        Ok(lock)
    }

    pub fn save_to(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| Error::Io(format!("creating {}: {e}", parent.display())))?;
        }
        let text = toml::to_string_pretty(self).map_err(|e| Error::Config(e.to_string()))?;
        let write_error = |e| Error::Io(format!("writing {}: {e}", path.display()));
        let target = if path.is_symlink() {
            path.canonicalize().map_err(write_error)?
        } else {
            path.to_owned()
        };
        let mut staged = tempfile::NamedTempFile::new_in(target.parent().unwrap_or(Path::new(".")))
            .map_err(write_error)?;
        std::io::Write::write_all(&mut staged, text.as_bytes()).map_err(write_error)?;
        staged.as_file().sync_all().map_err(write_error)?;
        staged.persist(target).map_err(|e| write_error(e.error))?;
        Ok(())
    }
}

/// Pure precedence: override → env → configured. Each candidate is trimmed of trailing slashes and
/// dropped if empty, so e.g. an empty `--server ""` falls through to the next source.
fn resolve(
    override_url: Option<&str>,
    env_url: Option<String>,
    configured: Option<String>,
) -> Option<String> {
    fn normalize(s: String) -> Option<String> {
        let trimmed = s.trim().trim_end_matches('/').to_string();
        (!trimmed.is_empty()).then_some(trimmed)
    }
    override_url
        .map(str::to_string)
        .and_then(normalize)
        .or_else(|| env_url.and_then(normalize))
        .or_else(|| configured.and_then(normalize))
}

/// Resolve the command-line or environment server without opening local configuration.
pub fn server_url_override(override_url: Option<&str>) -> Option<String> {
    resolve(override_url, std::env::var(SERVER_ENV).ok(), None)
}

/// Resolve the server URL: override → `SOTTO_SERVER` → saved config → the hosted instance.
pub fn server_url(override_url: Option<&str>, config_path: &Path) -> Result<String> {
    Ok(explicit_server_url(override_url, config_path)?
        .unwrap_or_else(|| DEFAULT_SERVER.to_string()))
}

/// Resolve an explicitly named server (override → `SOTTO_SERVER` → saved config), with NO hosted
/// fallback - `None` means nothing named one. Machine mode uses this so a misconfigured CI job
/// fails loudly instead of sending its bearer token to a server the token wasn't minted for.
pub fn explicit_server_url(
    override_url: Option<&str>,
    config_path: &Path,
) -> Result<Option<String>> {
    let env_url = std::env::var(SERVER_ENV).ok();
    let configured = GlobalConfig::load_from(config_path)?.and_then(|c| c.server_url);
    Ok(resolve(override_url, env_url, configured))
}

/// Resolve the web-app origin for share links: the configured `web_url` if set, else the server URL
/// (same-origin deploy).
pub fn web_base(config_path: &Path) -> Result<String> {
    let web = GlobalConfig::load_from(config_path)?.and_then(|c| c.web_url);
    match web
        .map(|w| w.trim().trim_end_matches('/').to_string())
        .filter(|w| !w.is_empty())
    {
        Some(web) => Ok(web),
        None => server_url(None, config_path),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let config = GlobalConfig {
            server_url: Some("https://api.sotto.dev".into()),
            web_url: Some("https://app.sotto.dev".into()),
            theme: None,
            last_user_id: Some("user-1".into()),
        };
        config.save_to(&path).unwrap();
        assert_eq!(GlobalConfig::load_from(&path).unwrap().unwrap(), config);
    }

    #[test]
    fn load_missing_is_none() {
        let dir = tempfile::tempdir().unwrap();
        assert!(GlobalConfig::load_from(&dir.path().join("nope.toml"))
            .unwrap()
            .is_none());
    }

    #[test]
    fn parse_error_names_path_with_spaces() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("global config");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        let broken = "theme = [\n";
        std::fs::write(&path, broken).unwrap();

        let error = GlobalConfig::load_from(&path).unwrap_err();
        assert_eq!(error.exit_code(), 1);
        let rendered = error.to_string();
        let path_text = path.display().to_string();
        assert!(
            matches!(error, Error::Config(message) if message.contains(&path_text)),
            "{rendered}"
        );
        assert!(
            rendered.contains("TOML parse error at line 1, column 11"),
            "{rendered}"
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), broken);
    }

    #[test]
    fn load_invalid_utf8_names_path_and_reading_operation() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("global config");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        let bytes = [0xff, 0xfe];
        std::fs::write(&path, bytes).unwrap();

        let error = GlobalConfig::load_from(&path).unwrap_err();
        assert_eq!(error.exit_code(), 5);
        let rendered = error.to_string();
        let path_text = path.display().to_string();
        assert!(
            matches!(
                error,
                Error::Io(message)
                    if message.contains("reading")
                        && message.contains(&path_text)
                        && message.contains("stream did not contain valid UTF-8")
            ),
            "{rendered}"
        );
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
    }

    #[test]
    fn save_to_directory_path_names_writing_operation() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("global config");
        let path = dir.join("config.toml");
        std::fs::create_dir_all(&path).unwrap();

        let error = GlobalConfig::default().save_to(&path).unwrap_err();
        assert_eq!(error.exit_code(), 5);
        let rendered = error.to_string();
        let path_text = path.display().to_string();
        assert!(
            matches!(
                error,
                Error::Io(message) if message.contains("writing") && message.contains(&path_text)
            ),
            "{rendered}"
        );
        assert!(path.is_dir(), "{path_text} should remain a directory");
    }

    #[test]
    fn save_parent_obstructed_by_file_names_creating_operation() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("global config");
        std::fs::create_dir_all(&dir).unwrap();
        let obstructed_parent = dir.join("nested dir");
        std::fs::write(&obstructed_parent, b"not a directory").unwrap();
        let path = obstructed_parent.join("config.toml");

        let error = GlobalConfig::default().save_to(&path).unwrap_err();
        assert_eq!(error.exit_code(), 5);
        let rendered = error.to_string();
        let parent_text = obstructed_parent.display().to_string();
        assert!(
            matches!(
                error,
                Error::Io(message)
                    if message.contains("creating") && message.contains(&parent_text)
            ),
            "{rendered}"
        );
        assert!(
            obstructed_parent.is_file(),
            "{parent_text} should remain an obstructing file"
        );
    }

    #[test]
    fn resolve_precedence_and_normalization() {
        assert_eq!(
            resolve(
                Some("https://a/"),
                Some("https://b".into()),
                Some("https://c".into())
            ),
            Some("https://a".into())
        );
        assert_eq!(
            resolve(None, Some("https://b/".into()), Some("https://c".into())),
            Some("https://b".into())
        );
        assert_eq!(
            resolve(
                None,
                Some("  https://b.example///  ".into()),
                Some("https://c".into())
            ),
            Some("https://b.example".into())
        );
        assert_eq!(
            resolve(None, Some("   ".into()), Some("https://c/".into())),
            Some("https://c".into())
        );
        assert_eq!(
            resolve(None, None, Some("https://c".into())),
            Some("https://c".into())
        );
        assert_eq!(resolve(None, None, None), None);
        assert_eq!(
            resolve(Some(""), None, Some("https://c".into())),
            Some("https://c".into())
        );
    }

    #[test]
    fn web_base_normalizes_configured_url_and_falls_back_when_blank() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let save = |web_url: Option<&str>| {
            GlobalConfig {
                server_url: Some("https://api.example.test".into()),
                web_url: web_url.map(str::to_owned),
                theme: None,
                last_user_id: None,
            }
            .save_to(&path)
            .unwrap();
        };

        save(Some("  https://web.example.test///  "));
        assert_eq!(web_base(&path).unwrap(), "https://web.example.test");

        save(Some("   "));
        assert_eq!(web_base(&path).unwrap(), "https://api.example.test");

        save(Some(""));
        assert_eq!(web_base(&path).unwrap(), "https://api.example.test");

        save(Some("https://web.example.test"));
        assert_eq!(web_base(&path).unwrap(), "https://web.example.test");
    }

    #[test]
    fn default_server_is_normalized_https() {
        // server_url returns DEFAULT_SERVER verbatim when nothing else resolves, so the constant
        // itself must already satisfy the normalisation invariants.
        assert!(DEFAULT_SERVER.starts_with("https://"));
        assert!(!DEFAULT_SERVER.ends_with('/'));
        assert_eq!(DEFAULT_SERVER.trim(), DEFAULT_SERVER);
    }

    #[test]
    fn saved_config_beats_the_hosted_default() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        GlobalConfig {
            server_url: Some("https://self.hosted".into()),
            web_url: None,
            theme: None,
            last_user_id: None,
        }
        .save_to(&path)
        .unwrap();
        // (env-var precedence is covered by the pure `resolve` tests; mutating the real
        // process environment here would race with parallel tests)
        assert_eq!(server_url(None, &path).unwrap(), "https://self.hosted");
        assert_eq!(
            explicit_server_url(None, &path).unwrap(),
            Some("https://self.hosted".into())
        );
    }
}
