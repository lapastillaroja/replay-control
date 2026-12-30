//! Offline RC Insider grants. Only the service sees the signed code.
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use replay_control_core::insiders::Access;
use ring::signature::{ED25519, UnparsedPublicKey};
use tempfile::NamedTempFile;

const LIMIT: usize = 512;

#[derive(Clone, Copy)]
enum Grant {
    Missing,
    Invalid,
    Verified { start: u64, expires: u64 },
}

impl Grant {
    fn status(self, now: u64) -> Access {
        match self {
            Self::Missing => Access::Inactive,
            Self::Invalid => Access::Invalid,
            Self::Verified { start, .. } if now < start => Access::NotYetValid,
            Self::Verified { expires, .. } if now >= expires => Access::Expired,
            Self::Verified { expires, .. } => Access::Active { expires },
        }
    }
}

fn verify(code: &str, key: &[u8]) -> Option<Grant> {
    if code.len() > LIMIT {
        return None;
    }
    let (payload, signature) = code.rsplit_once('.')?;
    let signature = URL_SAFE_NO_PAD.decode(signature).ok()?;
    UnparsedPublicKey::new(&ED25519, key)
        .verify(payload.as_bytes(), &signature)
        .ok()?;
    let dates = payload.strip_prefix("rc1.k1.replay-control.")?;
    let (start, expires) = dates.split_once('.')?;
    let start = start.parse().ok()?;
    let expires = expires.parse().ok()?;
    (start < expires).then_some(Grant::Verified { start, expires })
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub struct Insiders {
    path: Option<PathBuf>,
    key: Vec<u8>,
    grant: Mutex<Grant>,
    development: bool,
}

impl Insiders {
    pub fn open(root: Option<&Path>) -> Self {
        let key = option_env!("RC_INSIDER_PUBLIC_KEY")
            .and_then(|s| URL_SAFE_NO_PAD.decode(s).ok())
            .unwrap_or_default();
        let development = cfg!(debug_assertions)
            && std::env::var("REPLAY_CONTROL_TEST_INSIDERS").as_deref() == Ok("1");
        Self::load(root, key, development)
    }

    fn load(root: Option<&Path>, key: Vec<u8>, development: bool) -> Self {
        let path = root.map(|dir| dir.join("rc-insider.code"));
        let grant = match path.as_deref().map(|file| read_grant(file, &key)) {
            Some(Ok(grant)) => grant,
            Some(Err(err)) if err.kind() != io::ErrorKind::NotFound => Grant::Invalid,
            _ => Grant::Missing,
        };
        Self {
            path,
            key,
            grant: Mutex::new(grant),
            development,
        }
    }

    pub fn status(&self) -> Access {
        let status = self.grant.lock().expect("insider grant").status(now());
        if self.development && status == Access::Inactive {
            Access::Development
        } else {
            status
        }
    }

    pub fn configured(&self) -> bool {
        self.key.len() == 32 && self.path.is_some()
    }

    pub fn replace(&self, code: Option<&str>) -> io::Result<()> {
        let path = self.path.as_ref().ok_or(io::ErrorKind::PermissionDenied)?;
        let mut current = self.grant.lock().expect("insider grant");
        if let Some(code) = code {
            let code = code.trim();
            let grant = verify(code, &self.key).ok_or(io::ErrorKind::InvalidInput)?;
            if !matches!(grant.status(now()), Access::Active { .. }) {
                return Err(io::ErrorKind::InvalidInput.into());
            }
            let mut file = NamedTempFile::new_in(path.parent().unwrap())?;
            file.write_all(code.as_bytes())?;
            file.as_file().sync_all()?;
            file.persist(path)?;
            *current = grant;
        } else {
            match fs::remove_file(path) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
                _ => *current = Grant::Missing,
            }
        }
        Ok(())
    }
}

fn read_grant(path: &Path, key: &[u8]) -> io::Result<Grant> {
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_file() || metadata.mode() & 0o077 != 0 || metadata.len() > LIMIT as u64 {
        return Ok(Grant::Invalid);
    }
    let mut code = String::new();
    File::open(path)?
        .take(LIMIT as u64 + 1)
        .read_to_string(&mut code)?;
    Ok(verify(code.trim(), key).unwrap_or(Grant::Invalid))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::rand::SystemRandom;
    use ring::signature::{Ed25519KeyPair, KeyPair};
    use tempfile::tempdir;

    fn key_pair() -> Ed25519KeyPair {
        let pkcs8 = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
        Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap()
    }

    fn sign(key: &Ed25519KeyPair, payload: &str) -> String {
        format!(
            "{payload}.{}",
            URL_SAFE_NO_PAD.encode(key.sign(payload.as_bytes()))
        )
    }

    #[test]
    fn verifies_product_key_and_validity_window() {
        let key = key_pair();
        let public = key.public_key().as_ref();
        let code = sign(&key, "rc1.k1.replay-control.10.20");
        let grant = verify(&code, public).unwrap();
        assert_eq!(grant.status(9), Access::NotYetValid);
        assert_eq!(grant.status(10), Access::Active { expires: 20 });
        assert_eq!(grant.status(20), Access::Expired);
        assert!(verify(&code, key_pair().public_key().as_ref()).is_none());
        assert!(verify(&code.replace("20", "21"), public).is_none());
        assert!(verify(&"x".repeat(513), public).is_none());
        for invalid in [
            "rc1.k1.replayos.10.20",
            "rc1.k2.replay-control.10.20",
            "rc1.k1.replay-control.20.20",
            "rc1.k1.replay-control.1.9.admin",
        ] {
            assert!(verify(&sign(&key, invalid), public).is_none());
        }
    }

    #[test]
    fn private_atomic_rotation_survives_restart_and_bad_replacements() {
        let dir = tempdir().unwrap();
        let key = key_pair();
        let open = || Insiders::load(Some(dir.path()), key.public_key().as_ref().to_vec(), false);
        let store = open();
        for expires in [now() + 120, now() + 240] {
            let code = sign(&key, &format!("rc1.k1.replay-control.1.{expires}"));
            store.replace(Some(&code)).unwrap();
            assert!(store.replace(Some("invalid")).is_err());
            assert!(
                store
                    .replace(Some(&sign(&key, "rc1.k1.replay-control.1.2")))
                    .is_err()
            );
            assert_eq!(open().status(), Access::Active { expires });
            let path = store.path.as_ref().unwrap();
            assert_eq!(fs::metadata(path).unwrap().mode() & 0o777, 0o600);
        }
        store.replace(None).unwrap();
        assert_eq!(open().status(), Access::Inactive);
    }
}
