//! OS keychain abstraction.
//!
//! A small byte-oriented key→value store, behind a trait so the session logic stays unit-testable
//! with [`MemoryKeychain`] while real runs use [`OsKeychain`] (the platform credential store via
//! the `keyring` crate). The CLI stores two things here: the persistent secret key and the
//! TTL-bounded session (the cached master key + its expiry).

use crate::error::{Error, Result};

/// A byte-oriented secret store keyed by a short name.
pub trait Keychain {
    /// Serialise changes to a shared OS session slot across local CLI processes.
    /// In-memory test keychains have no cross-process state.
    fn session_guard(&self, _wait: bool) -> Result<Option<std::fs::File>> {
        Ok(None)
    }

    /// Fetch a stored value, or `None` if absent.
    fn get(&self, key: &str) -> Result<Option<Vec<u8>>>;
    /// Store (or replace) a value.
    fn set(&self, key: &str, value: &[u8]) -> Result<()>;
    /// Remove a value; a no-op if it doesn't exist.
    fn delete(&self, key: &str) -> Result<()>;
}

/// The platform credential store (macOS Keychain, Windows Credential Manager, Linux Secret
/// Service) via the `keyring` crate.
pub struct OsKeychain {
    service: String,
}

impl OsKeychain {
    /// Create a keychain scoped to the given service name (e.g. `"sotto"`).
    pub fn new(service: impl Into<String>) -> Self {
        Self {
            service: service.into(),
        }
    }

    fn entry(&self, key: &str) -> Result<keyring::Entry> {
        keyring::Entry::new(&self.service, key).map_err(|e| Error::Keychain(e.to_string()))
    }
}

impl Default for OsKeychain {
    fn default() -> Self {
        Self::new("sotto")
    }
}

impl Keychain for OsKeychain {
    fn session_guard(&self, wait: bool) -> Result<Option<std::fs::File>> {
        // The keychain service is shared even when SOTTO_DATA_DIR selects another store.
        let dir = crate::paths::platform_data_dir()
            .ok_or_else(|| Error::Io("could not determine the session lock directory".into()))?;
        Ok(Some(lock_session_slot(&dir, wait)?))
    }

    fn get(&self, key: &str) -> Result<Option<Vec<u8>>> {
        match self.entry(key)?.get_secret() {
            Ok(value) => Ok(Some(value)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(Error::Keychain(e.to_string())),
        }
    }

    fn set(&self, key: &str, value: &[u8]) -> Result<()> {
        self.entry(key)?
            .set_secret(value)
            .map_err(|e| Error::Keychain(e.to_string()))
    }

    fn delete(&self, key: &str) -> Result<()> {
        match self.entry(key)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(Error::Keychain(e.to_string())),
        }
    }
}

fn lock_session_slot(dir: &std::path::Path, wait: bool) -> Result<std::fs::File> {
    std::fs::create_dir_all(dir)?;
    let file = std::fs::File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join("session.lock"))?;
    if wait {
        file.lock()?;
    } else {
        file.try_lock().map_err(|error| match error {
            std::fs::TryLockError::WouldBlock => {
                Error::Io("session is changing, retry the operation".into())
            }
            std::fs::TryLockError::Error(error) => error.into(),
        })?;
    }
    Ok(file)
}

#[test]
fn session_slot_contention_returns_without_waiting_for_release() {
    let dir = tempfile::tempdir().unwrap();
    let guard = lock_session_slot(dir.path(), true).unwrap();
    let path = dir.path().to_owned();
    let (send, receive) = std::sync::mpsc::channel();
    let worker = std::thread::spawn(move || {
        let _ = send.send(lock_session_slot(&path, false).is_err());
    });
    let result = receive.recv_timeout(std::time::Duration::from_secs(2));
    drop(guard);
    worker.join().unwrap();
    assert_eq!(result, Ok(true));
}

#[test]
fn session_slot_is_exclusive_until_the_guard_drops() {
    let dir = tempfile::tempdir().unwrap();
    let guard = lock_session_slot(dir.path(), true).unwrap();
    let other = std::fs::File::open(dir.path().join("session.lock")).unwrap();
    assert!(matches!(
        other.try_lock(),
        Err(std::fs::TryLockError::WouldBlock)
    ));
    drop(guard);
    other.try_lock().unwrap();
}

/// An in-memory keychain for tests. Not for production use - it offers no at-rest protection.
#[derive(Default)]
pub struct MemoryKeychain {
    items: std::sync::Mutex<std::collections::HashMap<String, Vec<u8>>>,
}

impl MemoryKeychain {
    /// Lock the map, turning a poisoned mutex into an error rather than aborting the process.
    fn locked(
        &self,
    ) -> Result<std::sync::MutexGuard<'_, std::collections::HashMap<String, Vec<u8>>>> {
        self.items
            .lock()
            .map_err(|_| Error::Keychain("memory keychain lock poisoned".into()))
    }
}

impl Keychain for MemoryKeychain {
    fn get(&self, key: &str) -> Result<Option<Vec<u8>>> {
        Ok(self.locked()?.get(key).cloned())
    }

    fn set(&self, key: &str, value: &[u8]) -> Result<()> {
        self.locked()?.insert(key.to_string(), value.to_vec());
        Ok(())
    }

    fn delete(&self, key: &str) -> Result<()> {
        self.locked()?.remove(key);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_keychain_get_set_delete() {
        let kc = MemoryKeychain::default();
        assert!(kc.get("k").unwrap().is_none());
        kc.set("k", b"value").unwrap();
        assert_eq!(kc.get("k").unwrap().unwrap(), b"value");
        kc.set("k", b"updated").unwrap();
        assert_eq!(kc.get("k").unwrap().unwrap(), b"updated");
        kc.delete("k").unwrap();
        assert!(kc.get("k").unwrap().is_none());
        // delete of a missing key is a no-op
        kc.delete("k").unwrap();
    }
}
