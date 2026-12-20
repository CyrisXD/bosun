//! The desktop's keyring on Linux: the Secret Service (GNOME Keyring, KWallet, KeePassXC), spoken
//! to over D-Bus in Rust, so the static builds need no libsecret. A locked keyring is asked to
//! unlock, which is the desktop's own prompt; nothing here gets around it.
//!
//! Each call runs on a thread of its own with a time limit, so it can be made from anywhere and a
//! keyring that never answers (a prompt nobody sees) does not hold the daemon up for good.

/// The keyring, as the vault uses it. Tests put a stand-in here.
pub trait Ring: Send + Sync {
    /// The secret of the item with these attributes; `Ok(None)` when the keyring works and has
    /// no such item.
    fn find(&self, attrs: &[(&str, &str)]) -> Result<Option<Vec<u8>>, String>;
    /// Keep a secret under these attributes, replacing the item that has them.
    fn store(&self, label: &str, attrs: &[(&str, &str)], secret: &[u8]) -> Result<(), String>;
}

/// The session's own keyring.
pub struct Desktop;

impl Ring for Desktop {
    fn find(&self, attrs: &[(&str, &str)]) -> Result<Option<Vec<u8>>, String> {
        imp::find(attrs)
    }
    fn store(&self, label: &str, attrs: &[(&str, &str)], secret: &[u8]) -> Result<(), String> {
        imp::store(label, attrs, secret)
    }
}

/// The secret of the first item called `label` (browsers name their cookie password this way).
pub fn find_label(label: &str) -> Result<Option<Vec<u8>>, String> {
    imp::find_label(label)
}

/// Remove the items with these attributes.
pub fn forget(attrs: &[(&str, &str)]) -> Result<(), String> {
    imp::forget(attrs)
}

#[cfg(target_os = "linux")]
mod imp {
    use std::collections::HashMap;
    use std::future::Future;
    use std::time::Duration;

    use secret_service::{Collection, EncryptionType, SecretService};

    /// Long enough to type a password into the desktop's unlock prompt.
    const LIMIT: Duration = Duration::from_secs(45);

    fn run<T, F>(job: F) -> Result<T, String>
    where
        T: Send + 'static,
        F: Future<Output = Result<T, String>> + Send + 'static,
    {
        std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|e| e.to_string())?;
            rt.block_on(async {
                tokio::time::timeout(LIMIT, job)
                    .await
                    .map_err(|_| "the keyring did not answer in time".to_string())?
            })
        })
        .join()
        .map_err(|_| "the keyring call failed".to_string())?
    }

    fn said(e: secret_service::Error) -> String {
        e.to_string()
    }

    async fn unlocked<'a>(ss: &'a SecretService<'a>) -> Result<Collection<'a>, String> {
        let c = ss.get_default_collection().await.map_err(said)?;
        if c.is_locked().await.map_err(said)? {
            c.unlock().await.map_err(said)?;
        }
        Ok(c)
    }

    fn owned(attrs: &[(&str, &str)]) -> Vec<(String, String)> {
        attrs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    fn map(attrs: &[(String, String)]) -> HashMap<&str, &str> {
        attrs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect()
    }

    pub fn find(attrs: &[(&str, &str)]) -> Result<Option<Vec<u8>>, String> {
        let attrs = owned(attrs);
        run(async move {
            let ss = SecretService::connect(EncryptionType::Dh).await.map_err(said)?;
            let c = unlocked(&ss).await?;
            let items = c.search_items(map(&attrs)).await.map_err(said)?;
            match items.first() {
                Some(item) => Ok(Some(item.get_secret().await.map_err(said)?)),
                None => Ok(None),
            }
        })
    }

    pub fn find_label(label: &str) -> Result<Option<Vec<u8>>, String> {
        let label = label.to_string();
        run(async move {
            let ss = SecretService::connect(EncryptionType::Dh).await.map_err(said)?;
            let c = unlocked(&ss).await?;
            for item in c.get_all_items().await.map_err(said)? {
                // An item removed a moment ago is still listed for a while: it has no label to read.
                if item.get_label().await.is_ok_and(|l| l == label) {
                    return Ok(Some(item.get_secret().await.map_err(said)?));
                }
            }
            Ok(None)
        })
    }

    pub fn store(label: &str, attrs: &[(&str, &str)], secret: &[u8]) -> Result<(), String> {
        let (label, attrs, secret) = (label.to_string(), owned(attrs), secret.to_vec());
        run(async move {
            let ss = SecretService::connect(EncryptionType::Dh).await.map_err(said)?;
            let c = unlocked(&ss).await?;
            c.create_item(&label, map(&attrs), &secret, true, "text/plain").await.map_err(said)?;
            Ok(())
        })
    }

    pub fn forget(attrs: &[(&str, &str)]) -> Result<(), String> {
        let attrs = owned(attrs);
        run(async move {
            let ss = SecretService::connect(EncryptionType::Dh).await.map_err(said)?;
            let c = unlocked(&ss).await?;
            for item in c.search_items(map(&attrs)).await.map_err(said)? {
                item.delete().await.map_err(said)?;
            }
            Ok(())
        })
    }
}

#[cfg(not(target_os = "linux"))]
mod imp {
    const NONE: &str = "this system has no desktop keyring";

    pub fn find(_attrs: &[(&str, &str)]) -> Result<Option<Vec<u8>>, String> {
        Err(NONE.into())
    }
    pub fn find_label(_label: &str) -> Result<Option<Vec<u8>>, String> {
        Err(NONE.into())
    }
    pub fn store(_label: &str, _attrs: &[(&str, &str)], _secret: &[u8]) -> Result<(), String> {
        Err(NONE.into())
    }
    pub fn forget(_attrs: &[(&str, &str)]) -> Result<(), String> {
        Err(NONE.into())
    }
}
