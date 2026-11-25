//! Desktop credential backends: the operating system's keychain through
//! `keyring`, under a keyring service of each profile's own (see
//! [`profile`]), plus a plaintext file store that only test and debug builds
//! compile for isolated development containers.

use super::{CredentialStore, Slot};
use crate::error::{CoreError, Result};

mod profile;
#[cfg(secret_service)]
mod secret_service;

/// The keyring service every profile named its secrets under before each got
/// one of its own.
const SHARED_SERVICE: &str = "flectar-mail";
#[cfg(any(test, debug_assertions))]
const MAX_INSECURE_CREDENTIAL_FILE_BYTES: u64 = 1024 * 1024;

/// The operating system's keychain, under the keyring service of one profile.
#[derive(Debug)]
pub struct SystemCredentialStore {
    service: profile::ProfileService,
}

impl SystemCredentialStore {
    /// The keychain entries of the profile at `paths`.
    pub fn for_profile(paths: &crate::config::Paths) -> Self {
        Self {
            service: profile::ProfileService::of(paths),
        }
    }
}

/// Plaintext credential storage for isolated development containers. It is
/// compiled only for tests and debug builds and must never be used for a
/// distributable application.
#[cfg(any(test, debug_assertions))]
#[derive(Debug, Clone)]
pub struct DevelopmentFileCredentialStore {
    path: std::path::PathBuf,
}

#[cfg(any(test, debug_assertions))]
impl DevelopmentFileCredentialStore {
    pub fn new(path: impl Into<std::path::PathBuf>) -> Self {
        Self { path: path.into() }
    }
}

impl From<keyring::Error> for CoreError {
    fn from(error: keyring::Error) -> Self {
        let (cause, fallback) = match &error {
            keyring::Error::PlatformFailure(cause) => (
                cause,
                "the system keyring could not be reached; start or unlock it and try again",
            ),
            keyring::Error::NoStorageAccess(cause) => (
                cause,
                "the system keyring is locked or denied access; unlock it and try again",
            ),
            _ => return CoreError::Keyring(error.to_string()),
        };
        tracing::warn!(%error, "platform credential service is unavailable");
        #[cfg(secret_service)]
        if let Some(reason) = secret_service::unavailable_reason(cause.as_ref()) {
            return CoreError::CredentialStoreUnavailable(reason);
        }
        CoreError::CredentialStoreUnavailable(format!("{fallback} ({cause})"))
    }
}

fn entry(service: &str, account_id: i64, slot: &Slot) -> Result<keyring::Entry> {
    let user = format!("{account_id}:{}", slot.key());
    keyring::Entry::new(service, &user).map_err(Into::into)
}

/// Store `secret` in `entry`. A Secret Service session without a default
/// collection gets one first, as libsecret does.
fn set_password(entry: &keyring::Entry, secret: &str) -> Result<()> {
    let result = entry.set_password(secret);
    #[cfg(secret_service)]
    if result
        .as_ref()
        .is_err_and(secret_service::missing_default_collection)
    {
        secret_service::create_default_collection()?;
        return entry.set_password(secret).map_err(Into::into);
    }
    result.map_err(Into::into)
}

/// Whether `error` means nothing is stored. When no item matches, keyring also
/// searches the default collection for entries an older keyring wrote, and that
/// fails in a session without one; libsecret reports a missing item there. Like
/// libsecret, this trusts the provider's search, so a provider that hides its
/// items while it has no default collection reads as empty.
fn is_absent(error: &keyring::Error) -> bool {
    #[cfg(secret_service)]
    if secret_service::missing_default_collection(error) {
        return true;
    }
    matches!(error, keyring::Error::NoEntry)
}

/// Explicit test/debug fallback for machines without a Secret Service:
/// FLECTAR_MAIL_CREDENTIALS_INSECURE_FILE=<path> stores secrets as plaintext
/// JSON.
/// Release builds ignore this variable.
#[cfg(any(test, debug_assertions))]
fn insecure_file() -> Option<std::path::PathBuf> {
    std::env::var("FLECTAR_MAIL_CREDENTIALS_INSECURE_FILE")
        .ok()
        .filter(|p| !p.is_empty())
        .map(std::path::PathBuf::from)
}

#[cfg(any(test, debug_assertions))]
static INSECURE_FILE_LOCK: once_cell::sync::Lazy<std::sync::Mutex<()>> =
    once_cell::sync::Lazy::new(|| std::sync::Mutex::new(()));

#[cfg(any(test, debug_assertions))]
fn file_map(path: &std::path::Path) -> Result<std::collections::HashMap<String, String>> {
    use std::io::Read;

    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Default::default()),
        Err(error) => return Err(error.into()),
    };
    let mut bytes = Vec::new();
    file.take(MAX_INSECURE_CREDENTIAL_FILE_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_INSECURE_CREDENTIAL_FILE_BYTES {
        return Err(CoreError::Other(
            "insecure credential file exceeds its 1 MiB safety limit".into(),
        ));
    }
    serde_json::from_slice(&bytes)
        .map_err(|error| CoreError::Other(format!("invalid insecure credential file: {error}")))
}

#[cfg(any(test, debug_assertions))]
fn file_save(
    path: &std::path::Path,
    map: &std::collections::HashMap<String, String>,
) -> Result<()> {
    use std::io::Write;

    let bytes = serde_json::to_vec(map)?;
    if bytes.len() as u64 > MAX_INSECURE_CREDENTIAL_FILE_BYTES {
        return Err(CoreError::Other(
            "insecure credential file exceeds its 1 MiB safety limit".into(),
        ));
    }
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| std::path::Path::new("."));
    std::fs::create_dir_all(parent)?;
    let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
    temporary.write_all(&bytes)?;
    temporary.as_file_mut().sync_all()?;
    temporary
        .persist(path)
        .map_err(|error| CoreError::Io(error.error))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

#[cfg(any(test, debug_assertions))]
fn slot_key(account_id: i64, slot: &Slot) -> String {
    format!("{account_id}:{}", slot.key())
}

#[cfg(any(test, debug_assertions))]
impl CredentialStore for DevelopmentFileCredentialStore {
    fn store(&self, account_id: i64, slot: Slot, secret: &str) -> Result<()> {
        let _guard = INSECURE_FILE_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut map = file_map(&self.path)?;
        map.insert(slot_key(account_id, &slot), secret.to_string());
        file_save(&self.path, &map)
    }

    fn load(&self, account_id: i64, slot: Slot) -> Result<String> {
        let _guard = INSECURE_FILE_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        file_map(&self.path)?
            .remove(&slot_key(account_id, &slot))
            .ok_or_else(|| CoreError::Auth("no stored credential".into()))
    }

    fn delete(&self, account_id: i64, slot: Slot) -> Result<()> {
        let _guard = INSECURE_FILE_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut map = file_map(&self.path)?;
        map.remove(&slot_key(account_id, &slot));
        file_save(&self.path, &map)
    }

    fn delete_all(&self, account_id: i64) -> Result<()> {
        let _guard = INSECURE_FILE_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut map = file_map(&self.path)?;
        map.retain(|key, _| !key.starts_with(&format!("{account_id}:")));
        file_save(&self.path, &map)
    }
}

/// Keyring calls are blocking (D-Bus on Linux); call from spawn_blocking in async paths.
fn system_store(service: &str, account_id: i64, slot: Slot, secret: &str) -> Result<()> {
    set_password(&entry(service, account_id, &slot)?, secret)
}

fn system_load(service: &str, account_id: i64, slot: Slot) -> Result<String> {
    load_current_secret(service, account_id, &slot)?
        .ok_or_else(|| CoreError::Auth("no stored credential".into()))
}

fn load_current_secret(service: &str, account_id: i64, slot: &Slot) -> Result<Option<String>> {
    match entry(service, account_id, slot)?.get_password() {
        Ok(secret) => Ok(Some(secret)),
        Err(error) if is_absent(&error) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn system_delete_all(service: &str, account_id: i64) -> Result<()> {
    // The keyring cannot list entries: connection passwords are deleted with
    // their connections.
    for slot in [
        Slot::Password,
        Slot::RefreshToken,
        Slot::AccessToken,
        Slot::OAuthClientId,
        Slot::OAuthClientSecret,
        Slot::OAuthBundle,
        Slot::AiApiKey,
        Slot::AccountCaldavPassword,
        Slot::CarddavPassword,
        Slot::DeviceSync,
        Slot::SyncTrial,
        Slot::ProxyPassword,
        Slot::SmtpPassword,
    ] {
        system_delete(service, account_id, slot)?;
    }
    Ok(())
}

fn system_delete(service: &str, account_id: i64, slot: Slot) -> Result<()> {
    match entry(service, account_id, &slot)?.delete_credential() {
        Ok(()) => {}
        Err(error) if is_absent(&error) => {}
        Err(error) => return Err(error.into()),
    }
    Ok(())
}

/// The plaintext file [`insecure_file`] names, which takes the keyring's place.
#[cfg(any(test, debug_assertions))]
fn development_file() -> Option<DevelopmentFileCredentialStore> {
    insecure_file().map(DevelopmentFileCredentialStore::new)
}

impl CredentialStore for SystemCredentialStore {
    fn store(&self, account_id: i64, slot: Slot, secret: &str) -> Result<()> {
        #[cfg(any(test, debug_assertions))]
        if let Some(file) = development_file() {
            return file.store(account_id, slot, secret);
        }
        system_store(&self.service.get()?, account_id, slot, secret)
    }

    fn load(&self, account_id: i64, slot: Slot) -> Result<String> {
        #[cfg(any(test, debug_assertions))]
        if let Some(file) = development_file() {
            return file.load(account_id, slot);
        }
        system_load(&self.service.get()?, account_id, slot)
    }

    fn delete(&self, account_id: i64, slot: Slot) -> Result<()> {
        #[cfg(any(test, debug_assertions))]
        if let Some(file) = development_file() {
            return file.delete(account_id, slot);
        }
        system_delete(&self.service.get()?, account_id, slot)
    }

    fn delete_all(&self, account_id: i64) -> Result<()> {
        #[cfg(any(test, debug_assertions))]
        if let Some(file) = development_file() {
            return file.delete_all(account_id);
        }
        system_delete_all(&self.service.get()?, account_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unusable_platform_storage_keeps_the_platform_error() {
        let failure = keyring::Error::PlatformFailure(Box::new(std::io::Error::other("offline")));
        assert_eq!(
            CoreError::from(failure).to_string(),
            "secure credential storage is unavailable: the system keyring could not be reached; \
             start or unlock it and try again (offline)"
        );
        let denied = keyring::Error::NoStorageAccess(Box::new(std::io::Error::other("denied")));
        assert_eq!(
            CoreError::from(denied).to_string(),
            "secure credential storage is unavailable: the system keyring is locked or denied \
             access; unlock it and try again (denied)"
        );
        assert!(matches!(
            CoreError::from(keyring::Error::NoEntry),
            CoreError::Keyring(_)
        ));
    }

    #[cfg(secret_service)]
    #[test]
    fn secret_service_failures_say_what_to_fix() {
        use dbus_secret_service::Error;
        let reason = |error: keyring::Error| match CoreError::from(error) {
            CoreError::CredentialStoreUnavailable(reason) => reason,
            other => panic!("unexpected error: {other:?}"),
        };
        let bus = |name: &str, message: &str| {
            keyring::Error::PlatformFailure(Box::new(Error::Dbus(dbus::Error::new_custom(
                name, message,
            ))))
        };
        let access = |error: Error| keyring::Error::NoStorageAccess(Box::new(error));

        assert_eq!(
            reason(bus(
                "org.freedesktop.DBus.Error.ServiceUnknown",
                "The name org.freedesktop.secrets was not provided by any .service files"
            )),
            "no keyring service is running; install or start one that provides the Secret \
             Service, such as GNOME Keyring, KWallet or KeePassXC, and try again \
             (org.freedesktop.DBus.Error.ServiceUnknown: The name org.freedesktop.secrets was \
             not provided by any .service files)"
        );
        assert_eq!(
            reason(bus(
                "org.freedesktop.DBus.Error.Spawn.ChildExited",
                "Process org.freedesktop.secrets exited with status 1"
            )),
            "the keyring service failed to start (org.freedesktop.DBus.Error.Spawn.ChildExited: \
             Process org.freedesktop.secrets exited with status 1)"
        );
        assert_eq!(
            reason(bus(
                "org.freedesktop.DBus.Error.NameHasNoOwner",
                "Could not activate remote peer 'org.freedesktop.secrets': unit failed"
            )),
            "the keyring service failed to start (org.freedesktop.DBus.Error.NameHasNoOwner: \
             Could not activate remote peer 'org.freedesktop.secrets': unit failed)"
        );
        assert_eq!(
            reason(bus(
                "org.freedesktop.Secret.Error.IsLocked",
                "Cannot create an item in a locked collection"
            )),
            "the keyring is locked; unlock it and try again \
             (org.freedesktop.Secret.Error.IsLocked: Cannot create an item in a locked collection)"
        );
        assert_eq!(
            reason(bus(
                "org.freedesktop.DBus.Error.NoReply",
                "Did not receive a reply"
            )),
            "the keyring service failed (org.freedesktop.DBus.Error.NoReply: Did not receive a \
             reply)"
        );
        assert_eq!(
            reason(access(Error::Prompt)),
            "the keyring prompt was dismissed or could not be shown; try again and unlock or \
             create the keyring when asked"
        );
        assert_eq!(
            reason(access(Error::NoResult)),
            "the keyring service has no default keyring; choose one as the default in your \
             keyring manager and try again"
        );
        assert_eq!(
            reason(access(Error::Locked)),
            "the keyring is locked; unlock it and try again"
        );
    }

    #[cfg(secret_service)]
    #[test]
    fn a_session_without_a_default_collection_stores_nothing() {
        use dbus_secret_service::Error;
        assert!(is_absent(&keyring::Error::NoEntry));
        assert!(is_absent(&keyring::Error::NoStorageAccess(Box::new(
            Error::NoResult
        ))));
        assert!(!is_absent(&keyring::Error::NoStorageAccess(Box::new(
            Error::Prompt
        ))));
        assert!(!is_absent(&keyring::Error::PlatformFailure(Box::new(
            Error::NoResult
        ))));
    }

    #[test]
    fn insecure_file_is_bounded_strict_and_atomically_replaceable() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("credentials.json");
        std::fs::write(&path, b"not json").unwrap();
        assert!(file_map(&path).is_err());

        let first = std::collections::HashMap::from([("1:password".into(), "first".into())]);
        file_save(&path, &first).unwrap();
        assert_eq!(file_map(&path).unwrap(), first);

        let second = std::collections::HashMap::from([("2:password".into(), "second".into())]);
        file_save(&path, &second).unwrap();
        assert_eq!(file_map(&path).unwrap(), second);
        assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 1);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
    }

    #[test]
    fn development_file_store_round_trips_and_deletes_one_account() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("credentials.json");
        let store = DevelopmentFileCredentialStore::new(&path);
        store.store(7, Slot::RefreshToken, "refresh-token").unwrap();
        store.store(8, Slot::Password, "other-account").unwrap();
        assert_eq!(store.load(7, Slot::RefreshToken).unwrap(), "refresh-token");

        store.delete_all(7).unwrap();
        assert!(store.load(7, Slot::RefreshToken).is_err());
        assert_eq!(store.load(8, Slot::Password).unwrap(), "other-account");

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
    }
}
