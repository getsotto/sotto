//! The command layer - secret operations over the store, vault, and session.
//!
//! These methods hold **no IO**: no prompting, no printing. The binary resolves inputs (config,
//! password) and renders results; this layer is the testable core (driven with a mock keychain
//! in tests). Identity/session setup (`init`/`unlock`/`lock`) lives in [`crate::session`].

use crate::config::Config;
use crate::error::{Error, Result};
use crate::keychain::Keychain;
use crate::session::{self, MasterKey};
use crate::store::Store;
use crate::vault::Vault;

/// How one key compares across two environments.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffStatus {
    /// Present only in the left environment.
    OnlyLeft,
    /// Present only in the right environment.
    OnlyRight,
    /// Present in both with different values.
    Differs,
    /// Present in both with the same value.
    Equal,
}

/// One key of an environment diff, with both decrypted values (display is the caller's choice).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffEntry {
    pub name: String,
    pub status: DiffStatus,
    pub left: Option<Vec<u8>>,
    pub right: Option<Vec<u8>>,
}

/// What an `env copy` would (or did) change, by key.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CopyPlan {
    /// Keys new to the destination.
    pub create: Vec<String>,
    /// Keys whose destination value differs and gets overwritten.
    pub update: Vec<String>,
    /// Keys already equal - never rewritten (no pointless version bumps).
    pub unchanged: Vec<String>,
}

/// A snapshot of identity / session / project state for `status`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    /// Whether an identity has been set up.
    pub initialized: bool,
    /// Whether the session is currently unlocked.
    pub unlocked: bool,
    /// `(project name, active environment)` when a config is present.
    pub project: Option<(String, String)>,
}

/// One historical version of a secret with its decrypted value and creation timestamp.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecretHistoryItem {
    pub version: i64,
    pub created_at: i64,
    pub value: Option<Vec<u8>>,
}

/// Secret operations bound to a store and keychain.
pub struct App<'a> {
    store: &'a Store,
    pub(crate) keychain: &'a dyn Keychain,
}

impl<'a> App<'a> {
    pub fn new(store: &'a Store, keychain: &'a dyn Keychain) -> Self {
        Self { store, keychain }
    }

    /// Set (insert or update) a secret in the configured environment.
    pub fn set(&self, config: &Config, name: &str, value: &[u8]) -> Result<()> {
        self.vault(config)?.set(name, value)
    }

    /// Get a secret's value from the configured environment.
    pub fn get(&self, config: &Config, name: &str) -> Result<Vec<u8>> {
        self.vault(config)?.get(name)
    }

    /// List secret names in the configured environment, sorted.
    pub fn list(&self, config: &Config) -> Result<Vec<String>> {
        self.vault(config)?.list_names()
    }

    /// List secret names in the configured environment that start with `prefix`, sorted.
    /// The match is literal and case-sensitive.
    pub fn list_with_prefix(&self, config: &Config, prefix: &str) -> Result<Vec<String>> {
        let mut names = self.list(config)?;
        names.retain(|name| name.starts_with(prefix));
        Ok(names)
    }

    /// List secret items (name and version) in the configured environment, sorted by name.
    pub fn list_items(&self, config: &Config) -> Result<Vec<crate::vault::SecretItem>> {
        self.vault(config)?.list_items()
    }

    /// Remove a secret from the configured environment.
    pub fn remove(&self, config: &Config, name: &str) -> Result<()> {
        self.vault(config)?.delete(name)
    }

    /// Return the version history for a secret in the configured environment, newest first.
    pub fn secret_history(&self, config: &Config, name: &str) -> Result<Vec<SecretHistoryItem>> {
        let vault = self.vault(config)?;
        let secret_id = vault
            .find_id_by_name(name)?
            .ok_or_else(|| Error::NotFound(name.to_string()))?;
        let versions = self.store.secret_versions(&secret_id)?;
        let mut history = Vec::with_capacity(versions.len());
        for v in versions {
            let decrypted = vault
                .decrypt_at(&secret_id, v.version, &v.enc_value, &v.enc_data_key)
                .ok();
            history.push(SecretHistoryItem {
                version: v.version,
                created_at: v.created_at,
                value: decrypted,
            });
        }
        history.sort_by_key(|item| std::cmp::Reverse(item.version));
        Ok(history)
    }

    /// Restore an earlier version of a secret as a new version (rollback).
    pub fn rollback(&self, config: &Config, name: &str, version: i64) -> Result<()> {
        let vault = self.vault(config)?;
        let secret_id = vault
            .find_id_by_name(name)?
            .ok_or_else(|| Error::NotFound(name.to_string()))?;
        let versions = self.store.secret_versions(&secret_id)?;
        let target_ver = versions
            .into_iter()
            .find(|v| v.version == version)
            .ok_or_else(|| Error::NotFound(format!("`{name}` has no version {version}")))?;
        let value = vault
            .decrypt_at(
                &secret_id,
                version,
                &target_ver.enc_value,
                &target_ver.enc_data_key,
            )
            .map_err(|_| {
                Error::Input("that version does not decrypt under the current vault key".into())
            })?;
        vault.set(name, &value)?;
        Ok(())
    }

    /// All secrets in the configured environment as `(name, value)` pairs (for `run`/`export`).
    pub fn entries(&self, config: &Config) -> Result<Vec<(String, Vec<u8>)>> {
        self.vault(config)?.entries()
    }

    /// List the project's environments (names are plaintext metadata; no unlock needed).
    pub fn env_list(&self, config: &Config) -> Result<Vec<String>> {
        self.store.list_environments(&config.project_id)
    }

    /// Check for an exact live secret name in each environment of the configured project.
    pub fn env_locate(&self, config: &Config, name: &str) -> Result<Vec<(String, bool)>> {
        let master = self.require_unlocked()?;
        let keypair = session::account_keypair(self.store, &master)?;
        self.env_list(config)?
            .into_iter()
            .map(|env| {
                let vault = Vault::open(self.store, &keypair, &config.project_id, &env)?;
                let present = vault
                    .list_names()?
                    .iter()
                    .any(|candidate| candidate == name);
                Ok((env, present))
            })
            .collect()
    }

    /// Compare two environments of the configured project, key by key. Returns one entry per key
    /// in the union of both environments, sorted by name, with both (decrypted) values so the
    /// caller decides whether to display them (`--reveal`) or only the markers.
    pub fn env_diff(&self, config: &Config, left: &str, right: &str) -> Result<Vec<DiffEntry>> {
        let mut entries = std::collections::BTreeMap::new();
        for (name, value) in self.entries_for(config, left)? {
            entries.insert(name, (Some(value), None));
        }
        for (name, value) in self.entries_for(config, right)? {
            entries.entry(name).or_default().1 = Some(value);
        }

        Ok(entries
            .into_iter()
            .map(|(name, (left, right))| {
                let status = match (&left, &right) {
                    (Some(l), Some(r)) if l == r => DiffStatus::Equal,
                    (Some(_), Some(_)) => DiffStatus::Differs,
                    (Some(_), None) => DiffStatus::OnlyLeft,
                    (None, Some(_)) => DiffStatus::OnlyRight,
                    (None, None) => unreachable!("each name came from an environment"),
                };
                DiffEntry {
                    name,
                    status,
                    left,
                    right,
                }
            })
            .collect())
    }

    /// Plan (and with `apply`, perform) a copy of `src`'s secrets onto `dst` - the promotion flow.
    /// Add/update only: keys equal in both are skipped, and keys present only in `dst` are never
    /// deleted (no pruning - that's the prod-overwrite footgun this design avoids). When `only` is
    /// set, restrict the copy to that single named secret from `src` (returning [`Error::NotFound`]
    /// if it is absent). Values are re-encrypted under `dst`'s vault key through the normal set
    /// path, so versions and history behave as if each secret had been set by hand.
    pub fn env_copy(
        &self,
        config: &Config,
        src: &str,
        dst: &str,
        apply: bool,
        only: Option<&str>,
    ) -> Result<CopyPlan> {
        if src == dst {
            return Err(Error::Input(
                "source and destination environments are the same".into(),
            ));
        }
        let mut plan = CopyPlan::default();
        let src_entries = self.entries_for(config, src)?;
        let dst_vault = self.vault_for(config, dst)?;
        let selected = match only {
            Some(target) => {
                let entry = src_entries
                    .into_iter()
                    .find(|(name, _)| name == target)
                    .ok_or_else(|| Error::NotFound(target.to_string()))?;
                vec![entry]
            }
            None => src_entries,
        };
        let dst_map: std::collections::BTreeMap<_, _> = dst_vault.entries()?.into_iter().collect();
        for (name, value) in selected {
            let changed = match dst_map.get(&name) {
                Some(existing) if *existing == value => {
                    plan.unchanged.push(name);
                    continue;
                }
                Some(_) => &mut plan.update,
                None => &mut plan.create,
            };
            if apply {
                dst_vault.set(&name, &value)?;
            }
            changed.push(name);
        }
        Ok(plan)
    }

    /// All secrets of one named environment (not the config's active one).
    fn entries_for(&self, config: &Config, env: &str) -> Result<Vec<(String, Vec<u8>)>> {
        self.vault_for(config, env)?.entries()
    }

    /// Report identity / session / project state.
    pub fn status(&self, config: Option<&Config>) -> Result<Status> {
        Ok(Status {
            initialized: self.store.get_identity()?.is_some(),
            unlocked: session::current_master_key(self.keychain)?.is_some(),
            project: config.map(|c| (c.project.clone(), c.environment.clone())),
        })
    }

    /// Open the vault for the configured project/environment, requiring an unlocked session.
    pub(crate) fn vault(&self, config: &Config) -> Result<Vault<'a>> {
        self.vault_for(config, &config.environment)
    }

    /// Open the vault for a named environment of the configured project.
    fn vault_for(&self, config: &Config, env: &str) -> Result<Vault<'a>> {
        let master = self.require_unlocked()?;
        let keypair = session::account_keypair(self.store, &master)?;
        Vault::open(self.store, &keypair, &config.project_id, env)
    }

    fn require_unlocked(&self) -> Result<MasterKey> {
        session::current_master_key(self.keychain)?.ok_or(Error::Locked)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keychain::MemoryKeychain;
    use std::collections::BTreeMap;
    use std::time::Duration;

    /// Secret histories of one environment, keyed by name.
    type Histories = BTreeMap<String, Vec<SecretHistoryItem>>;

    /// An unlocked store + keychain with one project, plus its config.
    fn unlocked() -> (Store, MemoryKeychain, Config) {
        let store = Store::open_in_memory().unwrap();
        let keychain = MemoryKeychain::default();
        session::init(&store, &keychain, b"pw", Duration::from_secs(3600)).unwrap();
        let master = session::current_master_key(&keychain).unwrap().unwrap();
        let keypair = session::account_keypair(&store, &master).unwrap();
        let project = Vault::create_project(&store, &keypair, "acme").unwrap();
        let config = Config {
            project_id: project.id,
            project: "acme".into(),
            environment: "dev".into(),
            org_id: None,
        };
        (store, keychain, config)
    }

    #[test]
    fn set_get_list_remove_flow() {
        let (store, keychain, config) = unlocked();
        let app = App::new(&store, &keychain);

        app.set(&config, "DATABASE_URL", b"postgres://x").unwrap();
        app.set(&config, "API_KEY", b"sk-123").unwrap();
        assert_eq!(app.get(&config, "DATABASE_URL").unwrap(), b"postgres://x");
        assert_eq!(app.list(&config).unwrap(), vec!["API_KEY", "DATABASE_URL"]);

        app.remove(&config, "API_KEY").unwrap();
        assert_eq!(app.list(&config).unwrap(), vec!["DATABASE_URL"]);
        assert!(matches!(
            app.get(&config, "API_KEY"),
            Err(Error::NotFound(_))
        ));
    }

    #[test]
    fn list_with_prefix_matches_the_start_of_live_names_in_the_selected_environment() {
        let (store, keychain, config) = unlocked();
        let app = App::new(&store, &keychain);
        let staging = Config {
            environment: "staging".into(),
            ..config.clone()
        };
        for name in [
            "OLD_PAYMENTS_URL",
            "PAYMENTS_REGION",
            "PAYMENTS_URL",
            "payments_mode",
            "PAYMENTS_RETIRED",
        ] {
            app.set(&config, name, b"x").unwrap();
        }
        app.remove(&config, "PAYMENTS_RETIRED").unwrap();
        app.set(&staging, "PAYMENTS_STAGE", b"x").unwrap();

        assert_eq!(
            app.list_with_prefix(&config, "PAYMENTS_").unwrap(),
            vec!["PAYMENTS_REGION", "PAYMENTS_URL"]
        );
        assert_eq!(
            app.list_with_prefix(&staging, "PAYMENTS_").unwrap(),
            vec!["PAYMENTS_STAGE"]
        );
        assert!(app
            .list_with_prefix(&config, "BILLING_")
            .unwrap()
            .is_empty());
    }

    #[test]
    fn secret_commands_require_unlock() {
        let (store, keychain, config) = unlocked();
        session::lock(&keychain).unwrap();
        let app = App::new(&store, &keychain);
        assert!(matches!(app.set(&config, "X", b"v"), Err(Error::Locked)));
        assert!(matches!(app.get(&config, "X"), Err(Error::Locked)));
        assert!(matches!(app.list(&config), Err(Error::Locked)));
        assert!(matches!(app.entries(&config), Err(Error::Locked)));
    }

    #[test]
    fn env_list_and_status() {
        let (store, keychain, config) = unlocked();
        let app = App::new(&store, &keychain);

        assert_eq!(
            app.env_list(&config).unwrap(),
            vec!["dev", "prod", "staging"]
        );

        let status = app.status(Some(&config)).unwrap();
        assert!(status.initialized);
        assert!(status.unlocked);
        assert_eq!(status.project, Some(("acme".into(), "dev".into())));
    }

    #[test]
    fn env_locate_matches_exact_live_names_without_changing_project_state() {
        let (store, keychain, config) = unlocked();
        let app = App::new(&store, &keychain);
        let envs = app.env_list(&config).unwrap();
        assert_eq!(
            app.env_locate(&config, "PAYMENTS_URL").unwrap(),
            envs.iter()
                .cloned()
                .map(|env| (env, false))
                .collect::<Vec<_>>()
        );

        let prod = Config {
            environment: "prod".into(),
            ..config.clone()
        };
        let staging = Config {
            environment: "staging".into(),
            ..config.clone()
        };
        app.set(&config, "PAYMENTS_URL", b"old").unwrap();
        app.set(&config, "PAYMENTS_URL", &[0, 0xff]).unwrap();
        app.set(&prod, "PAYMENTS_URL", b"deleted").unwrap();
        app.remove(&prod, "PAYMENTS_URL").unwrap();
        app.set(&prod, "PAYMENTS_URL_BACKUP", b"similar").unwrap();
        app.set(&staging, "payments_url", b"").unwrap();

        let before = envs
            .iter()
            .map(|env| histories(&app, &config, env))
            .collect::<Vec<_>>();
        let status = app.status(Some(&config)).unwrap();
        assert_eq!(
            app.env_locate(&staging, "PAYMENTS_URL").unwrap(),
            vec![
                ("dev".into(), true),
                ("prod".into(), false),
                ("staging".into(), false)
            ]
        );
        assert_eq!(
            app.env_locate(&config, "payments_url").unwrap(),
            vec![
                ("dev".into(), false),
                ("prod".into(), false),
                ("staging".into(), true)
            ]
        );
        assert_eq!(app.env_list(&config).unwrap(), envs);
        assert_eq!(app.status(Some(&config)).unwrap(), status);
        assert_eq!(
            envs.iter()
                .map(|env| histories(&app, &config, env))
                .collect::<Vec<_>>(),
            before
        );
    }

    #[test]
    fn env_locate_propagates_name_listing_errors_and_requires_unlock() {
        let (store, keychain, config) = unlocked();
        let app = App::new(&store, &keychain);
        let empty = Config {
            project_id: store.create_project("empty").unwrap().id,
            ..config.clone()
        };
        assert!(app.env_locate(&empty, "PAYMENTS_URL").unwrap().is_empty());

        app.set(&config, "PAYMENTS_URL", b"present").unwrap();
        let staging = store
            .get_environment(&config.project_id, "staging")
            .unwrap()
            .unwrap();
        store
            .insert_secret("corrupt", &staging.id, b"bad name", b"", b"")
            .unwrap();
        assert!(matches!(
            app.env_locate(&config, "PAYMENTS_URL"),
            Err(Error::Crypto)
        ));

        session::lock(&keychain).unwrap();
        assert!(matches!(
            app.env_locate(&empty, "PAYMENTS_URL"),
            Err(Error::Locked)
        ));
    }

    #[test]
    fn status_without_config_or_session() {
        let store = Store::open_in_memory().unwrap();
        let keychain = MemoryKeychain::default();
        let app = App::new(&store, &keychain);
        let status = app.status(None).unwrap();
        assert!(!status.initialized);
        assert!(!status.unlocked);
        assert_eq!(status.project, None);
    }

    /// Seed dev + staging with an overlapping key set for the diff/copy tests:
    /// SHARED (equal), CHANGED (differs), DEV_ONLY, STG_ONLY. Every staging key and dev's
    /// CHANGED carry an earlier version, so copy tests can prove whole histories are retained.
    fn seeded_for_promotion() -> (Store, MemoryKeychain, Config) {
        let (store, keychain, config) = unlocked();
        let app = App::new(&store, &keychain);
        let dev = config.clone();
        let stg = Config {
            environment: "staging".into(),
            ..config.clone()
        };
        app.set(&dev, "SHARED", b"same").unwrap();
        app.set(&stg, "SHARED", b"shared-old").unwrap();
        app.set(&stg, "SHARED", b"same").unwrap();
        app.set(&dev, "CHANGED", b"dev-old").unwrap();
        app.set(&dev, "CHANGED", b"dev-value").unwrap();
        app.set(&stg, "CHANGED", b"stg-old").unwrap();
        app.set(&stg, "CHANGED", b"stg-value").unwrap();
        app.set(&dev, "DEV_ONLY", b"d").unwrap();
        app.set(&stg, "STG_ONLY", b"s-old").unwrap();
        app.set(&stg, "STG_ONLY", b"s").unwrap();
        (store, keychain, config)
    }

    /// Every live key of `env` with its full `App::secret_history` (newest first), so one
    /// before/after comparison covers key sets, version numbers, timestamps, and bytes.
    fn histories(app: &App<'_>, config: &Config, env: &str) -> Histories {
        let env_config = Config {
            environment: env.into(),
            ..config.clone()
        };
        app.list(&env_config)
            .unwrap()
            .into_iter()
            .map(|name| {
                let history = app.secret_history(&env_config, &name).unwrap();
                (name, history)
            })
            .collect()
    }

    /// One `(name, version, bytes)` row per record, by name and then newest first. Timestamps
    /// are left out on purpose: they are only compared, by equality, on retained records.
    fn versions(env: &Histories) -> Vec<(&str, i64, &[u8])> {
        let mut rows = Vec::new();
        for (name, history) in env {
            for item in history {
                let value = item.value.as_deref().expect("version decrypts");
                rows.push((name.as_str(), item.version, value));
            }
        }
        rows
    }

    #[test]
    fn env_diff_reports_presence_and_differences() {
        let (store, keychain, config) = seeded_for_promotion();
        let app = App::new(&store, &keychain);

        let diff = app.env_diff(&config, "dev", "staging").unwrap();
        let by_name: std::collections::HashMap<&str, &DiffEntry> =
            diff.iter().map(|e| (e.name.as_str(), e)).collect();
        assert_eq!(diff.len(), 4);
        assert_eq!(by_name["SHARED"].status, DiffStatus::Equal);
        assert_eq!(by_name["CHANGED"].status, DiffStatus::Differs);
        assert_eq!(by_name["CHANGED"].left.as_deref(), Some(&b"dev-value"[..]));
        assert_eq!(by_name["CHANGED"].right.as_deref(), Some(&b"stg-value"[..]));
        assert_eq!(by_name["DEV_ONLY"].status, DiffStatus::OnlyLeft);
        assert_eq!(by_name["STG_ONLY"].status, DiffStatus::OnlyRight);
        // Sorted by name.
        let names: Vec<&str> = diff.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["CHANGED", "DEV_ONLY", "SHARED", "STG_ONLY"]);
    }

    #[test]
    fn env_copy_dry_run_plans_without_writing() {
        let (store, keychain, config) = seeded_for_promotion();
        let app = App::new(&store, &keychain);

        let plan = app
            .env_copy(&config, "dev", "staging", false, None)
            .unwrap();
        assert_eq!(plan.create, vec!["DEV_ONLY"]);
        assert_eq!(plan.update, vec!["CHANGED"]);
        assert_eq!(plan.unchanged, vec!["SHARED"]);

        // Nothing was written: staging still has its own value and no DEV_ONLY.
        let stg = Config {
            environment: "staging".into(),
            ..config
        };
        assert_eq!(app.get(&stg, "CHANGED").unwrap(), b"stg-value");
        assert!(matches!(app.get(&stg, "DEV_ONLY"), Err(Error::NotFound(_))));
    }

    #[test]
    fn env_copy_applies_without_pruning() {
        let (store, keychain, config) = seeded_for_promotion();
        let app = App::new(&store, &keychain);

        let plan = app.env_copy(&config, "dev", "staging", true, None).unwrap();
        assert_eq!(plan.create, vec!["DEV_ONLY"]);
        assert_eq!(plan.update, vec!["CHANGED"]);

        let stg = Config {
            environment: "staging".into(),
            ..config.clone()
        };
        assert_eq!(app.get(&stg, "CHANGED").unwrap(), b"dev-value");
        assert_eq!(app.get(&stg, "DEV_ONLY").unwrap(), b"d");
        // Promotion never prunes: the destination-only key survives.
        assert_eq!(app.get(&stg, "STG_ONLY").unwrap(), b"s");
        // The source is untouched.
        assert!(matches!(
            app.get(&config, "STG_ONLY"),
            Err(Error::NotFound(_))
        ));

        // Re-copying is a no-op: everything is now unchanged.
        let again = app.env_copy(&config, "dev", "staging", true, None).unwrap();
        assert!(again.create.is_empty() && again.update.is_empty());
        assert_eq!(again.unchanged.len(), 3);
    }

    #[test]
    fn env_copy_dry_run_keeps_every_history() {
        let (store, keychain, config) = seeded_for_promotion();
        let app = App::new(&store, &keychain);
        let values_before = app.env_diff(&config, "dev", "staging").unwrap();
        let dev_before = histories(&app, &config, "dev");
        let stg_before = histories(&app, &config, "staging");
        assert_eq!(
            versions(&dev_before),
            [
                ("CHANGED", 2, b"dev-value".as_slice()),
                ("CHANGED", 1, b"dev-old".as_slice()),
                ("DEV_ONLY", 1, b"d".as_slice()),
                ("SHARED", 1, b"same".as_slice()),
            ]
        );
        assert_eq!(
            versions(&stg_before),
            [
                ("CHANGED", 2, b"stg-value".as_slice()),
                ("CHANGED", 1, b"stg-old".as_slice()),
                ("SHARED", 2, b"same".as_slice()),
                ("SHARED", 1, b"shared-old".as_slice()),
                ("STG_ONLY", 2, b"s".as_slice()),
                ("STG_ONLY", 1, b"s-old".as_slice()),
            ]
        );

        app.env_copy(&config, "dev", "staging", false, None)
            .unwrap();

        // Same keys, current values, versions, timestamps, and bytes on both sides.
        assert_eq!(
            app.env_diff(&config, "dev", "staging").unwrap(),
            values_before
        );
        assert_eq!(histories(&app, &config, "dev"), dev_before);
        let stg_after = histories(&app, &config, "staging");
        assert_eq!(stg_after, stg_before);
        assert!(!stg_after.contains_key("DEV_ONLY"));
    }

    #[test]
    fn env_copy_apply_appends_exactly_one_version_per_write() {
        let (store, keychain, config) = seeded_for_promotion();
        let app = App::new(&store, &keychain);
        let dev_values = app.entries(&config).unwrap();
        let dev_before = histories(&app, &config, "dev");
        let stg_before = histories(&app, &config, "staging");

        let plan = app.env_copy(&config, "dev", "staging", true, None).unwrap();
        assert_eq!(plan.create, vec!["DEV_ONLY"]);
        assert_eq!(plan.update, vec!["CHANGED"]);
        assert_eq!(plan.unchanged, vec!["SHARED"]);

        // CHANGED gains v3 and DEV_ONLY starts at v1, both with dev's latest bytes; nothing
        // else is written.
        let stg_after = histories(&app, &config, "staging");
        assert_eq!(
            versions(&stg_after),
            [
                ("CHANGED", 3, b"dev-value".as_slice()),
                ("CHANGED", 2, b"stg-value".as_slice()),
                ("CHANGED", 1, b"stg-old".as_slice()),
                ("DEV_ONLY", 1, b"d".as_slice()),
                ("SHARED", 2, b"same".as_slice()),
                ("SHARED", 1, b"shared-old".as_slice()),
                ("STG_ONLY", 2, b"s".as_slice()),
                ("STG_ONLY", 1, b"s-old".as_slice()),
            ]
        );
        // Every pre-existing destination record is retained exactly, timestamps included.
        assert_eq!(stg_after["CHANGED"][1..], stg_before["CHANGED"]);
        assert_eq!(stg_after["SHARED"], stg_before["SHARED"]);
        assert_eq!(stg_after["STG_ONLY"], stg_before["STG_ONLY"]);
        // The source is untouched.
        assert_eq!(app.entries(&config).unwrap(), dev_values);
        assert_eq!(histories(&app, &config, "dev"), dev_before);
    }

    #[test]
    fn env_copy_reapply_adds_no_versions() {
        let (store, keychain, config) = seeded_for_promotion();
        let app = App::new(&store, &keychain);
        app.env_copy(&config, "dev", "staging", true, None).unwrap();
        let dev_applied = histories(&app, &config, "dev");
        let stg_applied = histories(&app, &config, "staging");

        let again = app.env_copy(&config, "dev", "staging", true, None).unwrap();
        assert_eq!(
            again,
            CopyPlan {
                unchanged: vec!["CHANGED".into(), "DEV_ONLY".into(), "SHARED".into()],
                ..CopyPlan::default()
            }
        );
        assert_eq!(histories(&app, &config, "staging"), stg_applied);
        assert_eq!(histories(&app, &config, "dev"), dev_applied);
    }

    #[test]
    fn env_copy_only_selects_one_entry() {
        let (store, keychain, config) = seeded_for_promotion();
        let app = App::new(&store, &keychain);
        let stg = Config {
            environment: "staging".into(),
            ..config.clone()
        };
        let dev_before = histories(&app, &config, "dev");
        let stg_before = histories(&app, &config, "staging");

        // Dry-run plans only DEV_ONLY and writes nothing.
        let plan = app
            .env_copy(&config, "dev", "staging", false, Some("DEV_ONLY"))
            .unwrap();
        assert_eq!(
            plan,
            CopyPlan {
                create: vec!["DEV_ONLY".into()],
                ..CopyPlan::default()
            }
        );
        assert_eq!(app.get(&stg, "CHANGED").unwrap(), b"stg-value");
        assert!(matches!(app.get(&stg, "DEV_ONLY"), Err(Error::NotFound(_))));
        assert_eq!(histories(&app, &config, "staging"), stg_before);

        // Apply creates DEV_ONLY while leaving CHANGED, SHARED, and STG_ONLY untouched.
        let plan = app
            .env_copy(&config, "dev", "staging", true, Some("DEV_ONLY"))
            .unwrap();
        assert_eq!(
            plan,
            CopyPlan {
                create: vec!["DEV_ONLY".into()],
                ..CopyPlan::default()
            }
        );
        assert_eq!(app.get(&stg, "DEV_ONLY").unwrap(), b"d");
        assert_eq!(app.get(&stg, "CHANGED").unwrap(), b"stg-value");
        let stg_after = histories(&app, &config, "staging");
        assert_eq!(stg_after["CHANGED"], stg_before["CHANGED"]);
        assert_eq!(stg_after["SHARED"], stg_before["SHARED"]);
        assert_eq!(stg_after["STG_ONLY"], stg_before["STG_ONLY"]);
        assert_eq!(stg_after["DEV_ONLY"].len(), 1);
        assert_eq!(stg_after["DEV_ONLY"][0].version, 1);
        assert_eq!(
            stg_after["DEV_ONLY"][0].value.as_deref(),
            Some(b"d".as_slice())
        );
        assert_eq!(histories(&app, &config, "dev"), dev_before);

        // Selecting an already-equal key plans only unchanged.
        let plan = app
            .env_copy(&config, "dev", "staging", false, Some("SHARED"))
            .unwrap();
        assert_eq!(
            plan,
            CopyPlan {
                unchanged: vec!["SHARED".into()],
                ..CopyPlan::default()
            }
        );
        assert_eq!(histories(&app, &config, "staging"), stg_after);

        // A missing source name errors with NotFound and leaves staging untouched.
        assert!(matches!(
            app.env_copy(&config, "dev", "staging", true, Some("MISSING")),
            Err(Error::NotFound(_))
        ));
        assert_eq!(histories(&app, &config, "staging"), stg_after);
    }

    #[test]
    fn env_copy_rejects_same_env_and_missing_env() {
        let (store, keychain, config) = seeded_for_promotion();
        let app = App::new(&store, &keychain);
        assert!(matches!(
            app.env_copy(&config, "dev", "dev", false, None),
            Err(Error::Input(_))
        ));
        assert!(matches!(
            app.env_copy(&config, "dev", "nope", false, None),
            Err(Error::NotFound(_))
        ));
        assert!(matches!(
            app.env_diff(&config, "nope", "dev"),
            Err(Error::NotFound(_))
        ));
    }

    #[test]
    fn secret_history_and_rollback_flow() {
        let (store, keychain, config) = unlocked();
        let app = App::new(&store, &keychain);

        // Version 1
        app.set(&config, "API_KEY", b"v1-secret").unwrap();
        // Version 2
        app.set(&config, "API_KEY", b"v2-secret").unwrap();
        // Version 3
        app.set(&config, "API_KEY", b"v3-secret").unwrap();

        let history = app.secret_history(&config, "API_KEY").unwrap();
        assert_eq!(history.len(), 3);
        assert_eq!(history[0].version, 3);
        assert_eq!(history[0].value.as_deref(), Some(b"v3-secret".as_slice()));
        assert_eq!(history[1].version, 2);
        assert_eq!(history[1].value.as_deref(), Some(b"v2-secret".as_slice()));
        assert_eq!(history[2].version, 1);
        assert_eq!(history[2].value.as_deref(), Some(b"v1-secret".as_slice()));
        assert!(history[0].created_at >= history[1].created_at);

        // Roll back to version 2 (restores it as version 4)
        app.rollback(&config, "API_KEY", 2).unwrap();
        assert_eq!(app.get(&config, "API_KEY").unwrap(), b"v2-secret");

        let history_after = app.secret_history(&config, "API_KEY").unwrap();
        assert_eq!(history_after.len(), 4);
        assert_eq!(history_after[0].version, 4);
        assert_eq!(
            history_after[0].value.as_deref(),
            Some(b"v2-secret".as_slice())
        );

        // Non-existent secret or version errors
        assert!(matches!(
            app.secret_history(&config, "NON_EXISTENT"),
            Err(Error::NotFound(_))
        ));
        assert!(matches!(
            app.rollback(&config, "API_KEY", 999),
            Err(Error::NotFound(_))
        ));
    }

    #[test]
    fn rollback_restores_invalid_utf8_value_with_nul_bytes_exactly() {
        let (store, keychain, config) = unlocked();
        let app = App::new(&store, &keychain);

        // Synthetic bytes that are not valid UTF-8 (0xFF never occurs in UTF-8, 0x80 is a lone
        // continuation byte) and carry embedded NULs, so any text or C-string handling would
        // corrupt them.
        let v1: &[u8] = b"\xff\x00\x80bin\x00\xfe";
        let v2: &[u8] = b"\x00v2-binary\xc3";
        assert!(v1.contains(&0));
        assert_ne!(v1, v2);

        app.set(&config, "BLOB", v1).unwrap();
        app.set(&config, "BLOB", v2).unwrap();
        let before = app.secret_history(&config, "BLOB").unwrap();

        // Roll back to version 1 (restores it as version 3).
        app.rollback(&config, "BLOB", 1).unwrap();
        assert_eq!(app.get(&config, "BLOB").unwrap(), v1);

        let history = app.secret_history(&config, "BLOB").unwrap();
        let versions: Vec<i64> = history.iter().map(|item| item.version).collect();
        assert_eq!(versions, vec![3, 2, 1]);
        assert_eq!(history[0].value.as_deref(), Some(v1));
        assert_eq!(history[1].value.as_deref(), Some(v2));
        assert_eq!(history[2].value.as_deref(), Some(v1));
        // The earlier versions are left exactly as they were, timestamps included.
        assert_eq!(history[1..], before[..]);
    }

    #[test]
    fn rollback_restores_empty_value_as_present() {
        let (store, keychain, config) = unlocked();
        let app = App::new(&store, &keychain);

        let v1: &[u8] = b"";
        let v2: &[u8] = b"non-empty";

        app.set(&config, "EMPTY", v1).unwrap();
        app.set(&config, "EMPTY", v2).unwrap();
        let before = app.secret_history(&config, "EMPTY").unwrap();

        // Roll back to version 1 (restores it as version 3).
        app.rollback(&config, "EMPTY", 1).unwrap();
        // The restored value is present and empty, not missing.
        assert_eq!(app.get(&config, "EMPTY").unwrap(), Vec::<u8>::new());

        let history = app.secret_history(&config, "EMPTY").unwrap();
        let versions: Vec<i64> = history.iter().map(|item| item.version).collect();
        assert_eq!(versions, vec![3, 2, 1]);
        // `Some(empty)` rather than `None`: the empty versions decrypt successfully.
        assert_eq!(history[0].value.as_deref(), Some(v1));
        assert_eq!(history[1].value.as_deref(), Some(v2));
        assert_eq!(history[2].value.as_deref(), Some(v1));
        // The earlier versions are left exactly as they were, timestamps included.
        assert_eq!(history[1..], before[..]);
    }
}
