//! The server's secret key and what it protects.
//!
//! Secrets the console takes (an SMTP password, an OIDC client secret, a
//! connector's API key) are stored in Postgres encrypted with
//! XChaCha20-Poly1305 under one key, so a copy of the database alone
//! reveals none of them. The key comes from `WHOMAY_SECRET_KEY` (64 hex
//! digits) or, by default, a file the server writes once in its data
//! directory. Losing the key loses every stored secret and nothing else:
//! they are entered again.

use std::path::Path;
use std::sync::OnceLock;

use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{Key, XChaCha20Poly1305, XNonce};

pub const KEY_LEN: usize = 32;
const NONCE_LEN: usize = 24;
pub const KEY_FILE: &str = "secret.key";
pub const KEY_ENV: &str = "WHOMAY_SECRET_KEY";

static KEY: OnceLock<[u8; KEY_LEN]> = OnceLock::new();

#[derive(Debug, thiserror::Error)]
pub enum SecretError {
    #[error("no secret key is installed; the server sets one up at start")]
    NoKey,
    #[error("{KEY_ENV} must be 64 hex digits")]
    BadKey,
    #[error("could not read or write the secret key file {0}: {1}")]
    KeyFile(String, std::io::Error),
    #[error("a stored secret cannot be decrypted with this key; it was entered under another key")]
    Decrypt,
    #[error("a stored secret is malformed")]
    Malformed,
}

/// Makes a key the process's own. The first call wins, so a test process
/// may call it from several tests.
pub fn install(key: [u8; KEY_LEN]) {
    let _ = KEY.set(key);
}

pub fn installed() -> bool {
    KEY.get().is_some()
}

/// Installs a fresh random key, for tests and for running without a
/// data directory. Nothing encrypted under it survives the process.
pub fn install_ephemeral() {
    install(rand::random());
}

/// From `WHOMAY_SECRET_KEY` when set, else the key file in `dir`, written
/// on first use so the same deployment keeps the same key.
pub fn load_or_create(dir: &Path) -> Result<[u8; KEY_LEN], SecretError> {
    if let Ok(given) = std::env::var(KEY_ENV)
        && !given.trim().is_empty()
    {
        return parse(&given);
    }
    let path = dir.join(KEY_FILE);
    let at = || path.display().to_string();
    match std::fs::read_to_string(&path) {
        Ok(text) => parse(&text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let key: [u8; KEY_LEN] = rand::random();
            std::fs::create_dir_all(dir).map_err(|e| SecretError::KeyFile(at(), e))?;
            write_private(&path, &hex::encode(key)).map_err(|e| SecretError::KeyFile(at(), e))?;
            tracing::info!(path = %path.display(), "secret key created");
            Ok(key)
        }
        Err(e) => Err(SecretError::KeyFile(at(), e)),
    }
}

#[cfg(unix)]
fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    file.write_all(text.as_bytes())?;
    file.write_all(b"\n")
}

#[cfg(not(unix))]
fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    std::fs::write(path, format!("{text}\n"))
}

fn parse(hex_key: &str) -> Result<[u8; KEY_LEN], SecretError> {
    let bytes = hex::decode(hex_key.trim()).map_err(|_| SecretError::BadKey)?;
    bytes.try_into().map_err(|_| SecretError::BadKey)
}

/// Nonce then ciphertext, as stored.
pub fn encrypt(plain: &str) -> Result<Vec<u8>, SecretError> {
    let key = KEY.get().ok_or(SecretError::NoKey)?;
    let cipher = XChaCha20Poly1305::new(&Key::from(*key));
    let nonce: [u8; NONCE_LEN] = rand::random();
    let sealed = cipher
        .encrypt(&XNonce::from(nonce), plain.as_bytes())
        .map_err(|_| SecretError::Malformed)?;
    let mut out = nonce.to_vec();
    out.extend(sealed);
    Ok(out)
}

pub fn decrypt(stored: &[u8]) -> Result<String, SecretError> {
    let key = KEY.get().ok_or(SecretError::NoKey)?;
    if stored.len() < NONCE_LEN {
        return Err(SecretError::Malformed);
    }
    let (nonce, sealed) = stored.split_at(NONCE_LEN);
    let nonce: [u8; NONCE_LEN] = nonce.try_into().map_err(|_| SecretError::Malformed)?;
    let cipher = XChaCha20Poly1305::new(&Key::from(*key));
    let plain = cipher
        .decrypt(&XNonce::from(nonce), sealed)
        .map_err(|_| SecretError::Decrypt)?;
    String::from_utf8(plain).map_err(|_| SecretError::Malformed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_round_trip_and_differ_each_time() {
        install_ephemeral();
        let a = encrypt("hunter2").unwrap();
        let b = encrypt("hunter2").unwrap();
        assert_ne!(a, b, "a fresh nonce each time");
        assert_eq!(decrypt(&a).unwrap(), "hunter2");
        assert_eq!(decrypt(&b).unwrap(), "hunter2");
        let mut tampered = a.clone();
        let last = tampered.len() - 1;
        tampered[last] ^= 1;
        assert!(matches!(decrypt(&tampered), Err(SecretError::Decrypt)));
        assert!(matches!(decrypt(&a[..10]), Err(SecretError::Malformed)));
    }

    #[test]
    fn the_key_file_is_written_once_and_read_back() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("whomay-key-{}-{stamp}", std::process::id()));
        let first = load_or_create(&dir).unwrap();
        let again = load_or_create(&dir).unwrap();
        assert_eq!(first, again);
        let text = std::fs::read_to_string(dir.join(KEY_FILE)).unwrap();
        assert_eq!(text.trim().len(), KEY_LEN * 2);
        assert!(parse("zz").is_err());
        assert!(parse(&hex::encode([7u8; 16])).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
