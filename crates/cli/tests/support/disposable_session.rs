//! Real CLI sessions for tests that run serially on a disposable keyring.

use std::fs;
use std::path::Path;
use std::time::Duration;

use sotto_cli::config::Config;
use sotto_cli::keychain::{Keychain, MemoryKeychain, OsKeychain};
use sotto_cli::session;
use sotto_cli::store::Store;
use sotto_cli::vault::Vault;

const SESSION_ENTRY: &str = "session";

pub struct FixtureSession {
    pub memory: MemoryKeychain,
    keychain: OsKeychain,
    value: Vec<u8>,
}

impl FixtureSession {
    pub fn start(data: &Path) -> (Store, Self) {
        // SOTTO_DATA_DIR isolates the database, but the CLI uses a shared keychain service.
        assert_eq!(
            std::env::var("SOTTO_TEST_DISPOSABLE_KEYRING").as_deref(),
            Ok("1"),
            "run only with a disposable keyring as in the CI server job"
        );
        let keychain = OsKeychain::default();
        assert!(
            keychain.get(SESSION_ENTRY).unwrap().is_none(),
            "the disposable keyring must have no existing Sotto session"
        );

        // Keep the identity in memory. Only the short-lived session is shared with the CLI.
        fs::create_dir_all(data).unwrap();
        let store = Store::open(&data.join("store.db")).unwrap();
        let memory = MemoryKeychain::default();
        session::init(
            &store,
            &memory,
            b"fixture password",
            Duration::from_secs(300),
        )
        .unwrap();
        let value = memory.get(SESSION_ENTRY).unwrap().unwrap();
        keychain.set(SESSION_ENTRY, &value).unwrap();
        (
            store,
            Self {
                memory,
                keychain,
                value,
            },
        )
    }

    pub fn project(&self, store: &Store, directory: &Path, name: &str) -> Config {
        let master = session::current_master_key(&self.memory).unwrap().unwrap();
        let keypair = session::account_keypair(store, &master).unwrap();
        let config = Config {
            project_id: Vault::create_project(store, &keypair, name).unwrap().id,
            project: name.into(),
            environment: "dev".into(),
            org_id: None,
        };
        fs::create_dir_all(directory).unwrap();
        config.save_to(directory).unwrap();
        config
    }
}

impl Drop for FixtureSession {
    fn drop(&mut self) {
        match self.keychain.get(SESSION_ENTRY) {
            Ok(Some(value)) if value == self.value => {
                if let Err(error) = self.keychain.delete(SESSION_ENTRY) {
                    eprintln!("could not remove the test session: {error}");
                }
            }
            Err(error) => eprintln!("could not check the test session for removal: {error}"),
            _ => {}
        }
    }
}
