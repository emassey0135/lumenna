//! The platform's keychain, which keeps the one key a device's accounts are sealed with: Apple's
//! Keychain, Windows' Credential Manager, the Secret Service on a Linux desktop (GNOME Keyring,
//! KWallet). Android's Keystore and a browser's are reached from the app's own language, which hands
//! the key in ([`Lumenna::keep_accounts_with`](crate::Lumenna::keep_accounts_with)).

use super::Key;

/// What a keychain that cannot be asked now is said as.
pub(super) const SHUT: &str = "this device's keychain cannot be opened from here: unlock it, or open Lumenna's app on this device";

/// What an item is named as where a person looks through their keychain.
#[cfg(any(windows, target_vendor = "apple", target_os = "linux"))]
const LABEL: &str = "Lumenna accounts";

/// Where a key can be kept apart from the profile.
pub(super) trait Keychain {
    /// The key kept as `name`, if there is one; or, in a sentence, why it cannot be asked.
    fn key(&self, name: &str) -> Result<Option<Key>, String>;
    /// Keeps `key` as `name`; false where the device turns out to have no keychain.
    fn keep(&self, name: &str, key: &Key) -> Result<bool, String>;
    /// Forgets the key kept as `name`, if it can.
    fn forget(&self, name: &str);
}

/// This platform's.
pub(super) fn platform() -> Option<&'static dyn Keychain> {
    #[cfg(any(windows, target_vendor = "apple", target_os = "linux"))]
    return Some(&system::System);
    #[cfg(not(any(windows, target_vendor = "apple", target_os = "linux")))]
    None
}

#[cfg(target_vendor = "apple")]
mod system {
    use security_framework::passwords::{PasswordOptions, delete_generic_password_options, generic_password, set_generic_password_options};

    use super::{Key, Keychain, LABEL, SHUT};

    const SERVICE: &str = "dev.emassey0135.lumenna.accounts";
    /// `errSecItemNotFound`.
    const NOT_FOUND: i32 = -25300;

    pub(super) struct System;

    fn item(name: &str) -> PasswordOptions {
        PasswordOptions::new_generic_password(SERVICE, name)
    }

    fn shut(error: security_framework::base::Error) -> String {
        format!("{SHUT} ({error})")
    }

    impl Keychain for System {
        fn key(&self, name: &str) -> Result<Option<Key>, String> {
            match generic_password(item(name)) {
                Ok(key) => Ok(key.try_into().ok()),
                Err(error) if error.code() == NOT_FOUND => Ok(None),
                Err(error) => Err(shut(error)),
            }
        }

        fn keep(&self, name: &str, key: &Key) -> Result<bool, String> {
            #[allow(unused_mut, reason = "the Mac's own keychain takes no more")]
            let mut item = item(name);
            // A phone and a watch use it while locked, and it is never carried to another device by a
            // backup. The Mac's login keychain has neither, being unlocked with the person's session.
            #[cfg(not(target_os = "macos"))]
            {
                use security_framework::access_control::{ProtectionMode, SecAccessControl};
                let when = SecAccessControl::create_with_protection(Some(ProtectionMode::AccessibleAfterFirstUnlockThisDeviceOnly), 0);
                item.set_access_control(when.map_err(shut)?);
            }
            #[cfg(target_os = "macos")]
            item.set_label(LABEL);
            #[cfg(not(target_os = "macos"))]
            let _ = LABEL;
            set_generic_password_options(key, item).map(|()| true).map_err(shut)
        }

        fn forget(&self, name: &str) {
            let _ = delete_generic_password_options(item(name));
        }
    }
}

#[cfg(windows)]
mod system {
    use windows_sys::Win32::Foundation::{ERROR_NOT_FOUND, FILETIME, GetLastError};
    use windows_sys::Win32::Security::Credentials::{
        CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree, CredReadW, CredWriteW,
    };

    use super::{Key, Keychain, LABEL, SHUT};

    pub(super) struct System;

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    fn target(name: &str) -> Vec<u16> {
        wide(&format!("Lumenna/accounts/{name}"))
    }

    fn shut() -> String {
        format!("{SHUT} (error {})", unsafe { GetLastError() })
    }

    impl Keychain for System {
        fn key(&self, name: &str) -> Result<Option<Key>, String> {
            let target = target(name);
            let mut found: *mut CREDENTIALW = std::ptr::null_mut();
            // SAFETY: `target` ends in a nul and outlives the call, and `found` is written only where
            // it succeeds.
            if unsafe { CredReadW(target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut found) } == 0 {
                return if unsafe { GetLastError() } == ERROR_NOT_FOUND { Ok(None) } else { Err(shut()) };
            }
            // SAFETY: it succeeded, so `found` is a credential of the system's until `CredFree`, whose
            // blob is as long as it says.
            let key = unsafe {
                let held = &*found;
                let key = (!held.CredentialBlob.is_null())
                    .then(|| std::slice::from_raw_parts(held.CredentialBlob, held.CredentialBlobSize as usize).try_into().ok());
                CredFree(found.cast());
                key
            };
            Ok(key.flatten())
        }

        fn keep(&self, name: &str, key: &Key) -> Result<bool, String> {
            let (mut target, mut label, mut key) = (target(name), wide(LABEL), *key);
            let credential = CREDENTIALW {
                Flags: 0,
                Type: CRED_TYPE_GENERIC,
                TargetName: target.as_mut_ptr(),
                Comment: label.as_mut_ptr(),
                LastWritten: FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 },
                CredentialBlobSize: key.len() as u32,
                CredentialBlob: key.as_mut_ptr(),
                // This computer's: a roaming profile carries it nowhere.
                Persist: CRED_PERSIST_LOCAL_MACHINE,
                AttributeCount: 0,
                Attributes: std::ptr::null_mut(),
                TargetAlias: std::ptr::null_mut(),
                UserName: std::ptr::null_mut(),
            };
            // SAFETY: every pointer in it is to a buffer that outlives the call, which copies them.
            if unsafe { CredWriteW(&credential, 0) } == 0 { Err(shut()) } else { Ok(true) }
        }

        fn forget(&self, name: &str) {
            let target = target(name);
            // SAFETY: `target` ends in a nul and outlives the call.
            unsafe { CredDeleteW(target.as_ptr(), CRED_TYPE_GENERIC, 0) };
        }
    }
}

/// The Secret Service (`org.freedesktop.secrets`), asked over the session's bus. A key crosses that
/// bus as it is, as every program's does that opens a plain session: the bus is this person's own.
#[cfg(target_os = "linux")]
mod system {
    use std::collections::HashMap;

    use n0_future::StreamExt;
    use zbus::{Connection, ObjectPath, OwnedObjectPath, OwnedVariant, Proxy, Variant};

    use super::{Key, Keychain, LABEL, SHUT};

    const BUS: &str = "org.freedesktop.secrets";
    const SERVICE: &str = "/org/freedesktop/secrets";
    /// The collection a person's own secrets go in, whatever it is called.
    const DEFAULT: &str = "/org/freedesktop/secrets/aliases/default";

    pub(super) struct System;

    /// A secret as it crosses the bus: the session, the parameters (a plain one has none), the value
    /// and what kind it is.
    type Sent = (OwnedObjectPath, Vec<u8>, Vec<u8>, String);

    fn shut(error: zbus::Error) -> String {
        format!("{SHUT} ({error})")
    }

    fn attributes(name: &str) -> HashMap<&str, &str> {
        HashMap::from([("application", "dev.emassey0135.Lumenna"), ("accounts", name)])
    }

    /// The session's bus where something on it keeps secrets; none on a device with no desktop, or
    /// whose desktop has nothing that does. One that is there and does not answer is an error.
    async fn bus() -> Result<Option<Connection>, String> {
        let bus = match Connection::session().await {
            Ok(bus) => bus,
            Err(_) if !is_a_session() => return Ok(None),
            Err(error) => return Err(shut(error)),
        };
        let names = Proxy::new(&bus, "org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus").await.map_err(shut)?;
        let owned: bool = names.call("NameHasOwner", &(BUS,)).await.map_err(shut)?;
        if owned {
            return Ok(Some(bus));
        }
        // Asked to start it, if it is one the bus starts.
        let started: zbus::Result<u32> = names.call("StartServiceByName", &(BUS, 0_u32)).await;
        match started {
            Ok(_) => Ok(Some(bus)),
            Err(zbus::Error::FDO(error)) if matches!(*error, zbus::fdo::Error::ServiceUnknown(_)) => Ok(None),
            Err(error) => Err(shut(error)),
        }
    }

    /// Whether there is a session's bus to be on, whether or not it answers.
    fn is_a_session() -> bool {
        std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some()
            || std::env::var_os("XDG_RUNTIME_DIR").is_some_and(|directory| std::path::Path::new(&directory).join("bus").exists())
    }

    async fn at<'a>(bus: &Connection, path: impl TryInto<ObjectPath<'a>, Error: Into<zbus::Error>>, interface: &'a str) -> zbus::Result<Proxy<'a>> {
        Proxy::new(bus, BUS, path, interface).await
    }

    async fn plain_session(bus: &Connection) -> zbus::Result<OwnedObjectPath> {
        let service = at(bus, SERVICE, "org.freedesktop.Secret.Service").await?;
        let (_, session): (OwnedVariant, OwnedObjectPath) = service.call("OpenSession", &("plain", Variant::from(""))).await?;
        Ok(session)
    }

    /// Has the person asked what `prompt` asks, and says whether they did it.
    async fn asked(bus: &Connection, prompt: &OwnedObjectPath) -> zbus::Result<bool> {
        if prompt.as_str() == "/" {
            return Ok(true);
        }
        let prompt = at(bus, prompt.as_ref(), "org.freedesktop.Secret.Prompt").await?;
        let mut completed = prompt.receive_signal("Completed").await?;
        prompt.call::<_, _, ()>("Prompt", &("",)).await?;
        let Some(signal) = completed.next().await else { return Ok(false) };
        let (dismissed, _): (bool, OwnedVariant) = signal.body().deserialize()?;
        Ok(!dismissed)
    }

    async fn unlocked(bus: &Connection, path: &ObjectPath<'_>) -> zbus::Result<bool> {
        let service = at(bus, SERVICE, "org.freedesktop.Secret.Service").await?;
        let (_, prompt): (Vec<OwnedObjectPath>, OwnedObjectPath) = service.call("Unlock", &(vec![path],)).await?;
        asked(bus, &prompt).await
    }

    async fn found(bus: &Connection, name: &str) -> zbus::Result<Option<OwnedObjectPath>> {
        let service = at(bus, SERVICE, "org.freedesktop.Secret.Service").await?;
        let (open, locked): (Vec<OwnedObjectPath>, Vec<OwnedObjectPath>) = service.call("SearchItems", &(attributes(name),)).await?;
        Ok(open.into_iter().chain(locked).next())
    }

    async fn read(name: &str) -> Result<Option<Key>, String> {
        let bus = bus().await?.ok_or_else(|| SHUT.to_owned())?;
        let mut item = found(&bus, name).await.map_err(shut)?;
        if item.is_none() {
            // KWallet and KeePassXC say nothing of what is in a closed collection, so that none is there
            // is known only once it is open, or where there is no such collection.
            match unlocked(&bus, &ObjectPath::try_from(DEFAULT).map_err(|error| shut(error.into()))?).await {
                Ok(true) => item = found(&bus, name).await.map_err(shut)?,
                Ok(false) => return Err(SHUT.to_owned()),
                Err(zbus::Error::MethodError(name, ..)) if name.as_str() == "org.freedesktop.Secret.Error.NoSuchObject" => {}
                Err(error) => return Err(shut(error)),
            }
        }
        let Some(item) = item else { return Ok(None) };
        if !unlocked(&bus, &item.as_ref()).await.map_err(shut)? {
            return Err(SHUT.to_owned());
        }
        let secret = async {
            let session = plain_session(&bus).await?;
            let (secret,): (Sent,) = at(&bus, item.as_ref(), "org.freedesktop.Secret.Item").await?.call("GetSecret", &(session,)).await?;
            Ok(secret)
        };
        Ok(secret.await.map_err(shut)?.2.try_into().ok())
    }

    /// Whether `key` was kept: not where the person would not have it opened.
    async fn write(bus: &Connection, name: &str, key: &Key) -> zbus::Result<bool> {
        let collection = ObjectPath::try_from(DEFAULT)?;
        if !unlocked(bus, &collection).await? {
            return Ok(false);
        }
        let properties = HashMap::from([
            ("org.freedesktop.Secret.Item.Label", Variant::from(LABEL)),
            ("org.freedesktop.Secret.Item.Attributes", Variant::from(attributes(name))),
        ]);
        let secret = (plain_session(bus).await?, Vec::<u8>::new(), key.to_vec(), "application/octet-stream");
        let collection = at(bus, collection, "org.freedesktop.Secret.Collection").await?;
        let (_, prompt): (OwnedObjectPath, OwnedObjectPath) = collection.call("CreateItem", &(properties, secret, true)).await?;
        asked(bus, &prompt).await
    }

    /// Runs `work` to its end on a thread of its own, since a sign-in's renewal asks from a runtime,
    /// which waits for nothing.
    fn waited<T: Send>(work: impl Future<Output = T> + Send) -> Result<T, String> {
        std::thread::scope(|threads| threads.spawn(|| zbus::block_on(work)).join()).map_err(|_| SHUT.to_owned())
    }

    impl Keychain for System {
        fn key(&self, name: &str) -> Result<Option<Key>, String> {
            waited(read(name))?
        }

        fn keep(&self, name: &str, key: &Key) -> Result<bool, String> {
            waited(async {
                let Some(bus) = bus().await? else { return Ok(false) };
                match write(&bus, name, key).await {
                    Ok(true) => Ok(true),
                    Ok(false) => Err(SHUT.to_owned()),
                    Err(error) => Err(shut(error)),
                }
            })?
        }

        fn forget(&self, name: &str) {
            let _ = waited(async {
                let bus = bus().await.ok()??;
                let item = found(&bus, name).await.ok()??;
                let item = at(&bus, item.as_ref(), "org.freedesktop.Secret.Item").await.ok()?;
                item.call::<_, _, OwnedObjectPath>("Delete", &()).await.ok()
            });
        }
    }
}

/// Asks the real keychain, so only where a test may: `LUMENNA_TEST_KEYCHAIN=1`, in the test machines,
/// `none` on one that has none, or `broken` on one whose own does not start.
#[cfg(test)]
#[test]
fn a_key_kept_in_the_platforms_keychain_comes_back_until_it_is_forgotten() {
    let Ok(there) = std::env::var("LUMENNA_TEST_KEYCHAIN") else { return };
    let keychain = platform().expect("a keychain");
    let (name, key) = (format!("test-{}", std::process::id()), [7; 32]);
    if there == "broken" {
        assert!(keychain.keep(&name, &key).is_err() && keychain.key(&name).is_err());
        return;
    }
    if there == "none" {
        assert_eq!(keychain.keep(&name, &key), Ok(false));
        return;
    }
    assert_eq!(keychain.key(&name), Ok(None));
    assert_eq!(keychain.keep(&name, &key), Ok(true));
    assert_eq!(keychain.key(&name), Ok(Some(key)));
    keychain.forget(&name);
    assert_eq!(keychain.key(&name), Ok(None));
}
