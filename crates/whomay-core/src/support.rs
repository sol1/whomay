//! Support keys: whomay's honesty box.
//!
//! whomay is free software. Sol1, which builds it, asks each installation
//! for a one-off contribution and gives a key in return that makes the
//! ask go away. A key is a short payload (a format version, a random id
//! and the day it was issued) signed with an Ed25519 key Sol1 keeps; only
//! the public half is compiled in here, so a server checks a key offline
//! and nothing phones home. The id lets Sol1 keep a ledger of who paid
//! for which key. Under the AGPL anyone may remove the ask: the key is a
//! receipt, not a lock.
//!
//! Wire format, before encoding: `version (1) | id (8) | days since
//! 1970-01-01 as big-endian u32 (4) | Ed25519 signature over the 13
//! bytes before it (64)`. Encoded as unpadded base32 in groups of eight
//! behind `WHOMAY-`.

use std::fmt;

use data_encoding::BASE32_NOPAD;
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use time::{Date, Duration, Month};

/// What Sol1 asks for, as shown in the console.
pub const PRICE: &str = "$50";
/// Where to pay and receive a key.
pub const SUPPORT_URL: &str = "https://whomay.dev/support";
/// Where to ask Sol1 for help with whomay itself, whatever the answer to the ask.
pub const HELP_URL: &str = "https://whomay.dev/support/#help";
/// Every key starts with this.
pub const PREFIX: &str = "WHOMAY-";

const VERSION: u8 = 1;
const ID_LEN: usize = 8;
const PAYLOAD_LEN: usize = 1 + ID_LEN + 4;
const KEY_LEN: usize = PAYLOAD_LEN + 64;
const GROUP: usize = 8;

/// Sol1's public keys, newest first. A key verifies against any of them,
/// so the signing key can be rotated without the keys already issued
/// going bad. A fork with its own honesty box replaces these; a fork
/// without one removes the ask.
pub const PUBLIC_KEYS: &[[u8; 32]] = &[
    // Sol1, issued 2026-12-18.
    [
        0xf3, 0x11, 0x22, 0xda, 0x1a, 0xbd, 0x8e, 0xbe, 0x29, 0xc5, 0x6e, 0x26, 0x35, 0x68, 0x94,
        0xc7, 0xed, 0x9e, 0x43, 0xa3, 0x1f, 0x28, 0x43, 0x93, 0xef, 0x18, 0x7e, 0x61, 0x19, 0x51,
        0x2c, 0x1d,
    ],
];

/// What a valid key says about itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyInfo {
    /// The key's id, 16 hex digits; the ledger's handle for it.
    pub id: String,
    pub issued_on: Date,
}

/// Why a key was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyError {
    /// Not the shape of a key at all.
    Format,
    /// A format this build does not know.
    Version(u8),
    /// Well formed, but not signed by any key we trust.
    Signature,
}

impl fmt::Display for KeyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            KeyError::Format => write!(
                f,
                "that is not a whomay support key: one starts with {PREFIX} and is about 130 letters and digits"
            ),
            KeyError::Version(v) => write!(
                f,
                "this key is in format {v}, which this version of whomay does not know; update whomay"
            ),
            KeyError::Signature => write!(
                f,
                "the key does not check out: it was not issued by Sol1, or a character is wrong"
            ),
        }
    }
}

impl std::error::Error for KeyError {}

/// The key as typed, reduced to the bare encoding: case, spaces, dashes
/// and the prefix do not matter.
pub fn normalise(input: &str) -> String {
    let mut s: String = input
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| c.to_ascii_uppercase())
        .collect();
    if let Some(rest) = s.strip_prefix(PREFIX) {
        s = rest.to_string();
    } else if let Some(rest) = s.strip_prefix(PREFIX.trim_end_matches('-')) {
        s = rest.to_string();
    }
    s.chars().filter(|c| *c != '-').collect()
}

/// Check a key against Sol1's public keys.
pub fn verify(key: &str) -> Result<KeyInfo, KeyError> {
    verify_with(key, PUBLIC_KEYS)
}

/// Check a key against the given public keys.
pub fn verify_with(key: &str, public_keys: &[[u8; 32]]) -> Result<KeyInfo, KeyError> {
    let body = normalise(key);
    let bytes = BASE32_NOPAD
        .decode(body.as_bytes())
        .map_err(|_| KeyError::Format)?;
    if bytes.len() != KEY_LEN {
        return Err(KeyError::Format);
    }
    if bytes[0] != VERSION {
        return Err(KeyError::Version(bytes[0]));
    }
    let (payload, sig) = bytes.split_at(PAYLOAD_LEN);
    let sig = Signature::from_slice(sig).map_err(|_| KeyError::Signature)?;
    let trusted = public_keys.iter().any(|pk| {
        VerifyingKey::from_bytes(pk).is_ok_and(|vk| vk.verify_strict(payload, &sig).is_ok())
    });
    if !trusted {
        return Err(KeyError::Signature);
    }
    let id = payload[1..1 + ID_LEN]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let days = u32::from_be_bytes([payload[9], payload[10], payload[11], payload[12]]);
    Ok(KeyInfo {
        id,
        issued_on: epoch() + Duration::days(i64::from(days)),
    })
}

/// Sign a key for the given id and day. Sol1's side of the exchange.
pub fn issue(signing: &SigningKey, id: [u8; ID_LEN], issued_on: Date) -> String {
    let days = u32::try_from((issued_on - epoch()).whole_days()).unwrap_or(0);
    let mut bytes = Vec::with_capacity(KEY_LEN);
    bytes.push(VERSION);
    bytes.extend_from_slice(&id);
    bytes.extend_from_slice(&days.to_be_bytes());
    let sig = signing.sign(&bytes);
    bytes.extend_from_slice(&sig.to_bytes());
    format_key(&bytes)
}

/// A signing key from its 32 secret bytes.
pub fn signing_key(seed: &[u8; 32]) -> SigningKey {
    SigningKey::from_bytes(seed)
}

/// The public half of a signing key, as it goes into [`PUBLIC_KEYS`].
pub fn public_key(signing: &SigningKey) -> [u8; 32] {
    signing.verifying_key().to_bytes()
}

fn format_key(bytes: &[u8]) -> String {
    let encoded = BASE32_NOPAD.encode(bytes);
    let groups: Vec<&str> = encoded
        .as_bytes()
        .chunks(GROUP)
        .map(|c| std::str::from_utf8(c).expect("base32 is ascii"))
        .collect();
    format!("{PREFIX}{}", groups.join("-"))
}

fn epoch() -> Date {
    Date::from_calendar_date(1970, Month::January, 1).expect("a fixed date")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_key() -> SigningKey {
        signing_key(&[7u8; 32])
    }

    fn day() -> Date {
        Date::from_calendar_date(2026, Month::December, 18).unwrap()
    }

    #[test]
    fn a_key_round_trips() {
        let sk = test_key();
        let pk = public_key(&sk);
        let key = issue(&sk, [1, 2, 3, 4, 5, 6, 7, 8], day());
        assert!(key.starts_with(PREFIX));
        assert!(key.len() > 120 && key.len() < 150, "{}", key.len());
        let info = verify_with(&key, &[pk]).unwrap();
        assert_eq!(info.id, "0102030405060708");
        assert_eq!(info.issued_on, day());
    }

    #[test]
    fn typing_differences_do_not_matter() {
        let sk = test_key();
        let pk = public_key(&sk);
        let key = issue(&sk, [9; 8], day());
        let sloppy = format!(" {} ", key.to_ascii_lowercase().replace('-', " "));
        assert!(verify_with(&sloppy, &[pk]).is_ok());
        let bare = normalise(&key);
        assert!(!bare.contains('-'));
        assert!(verify_with(&bare, &[pk]).is_ok());
    }

    #[test]
    fn a_changed_character_fails_the_signature() {
        let sk = test_key();
        let pk = public_key(&sk);
        let key = issue(&sk, [9; 8], day());
        let mut chars: Vec<char> = key.chars().collect();
        let i = chars.len() - 3;
        chars[i] = if chars[i] == 'A' { 'B' } else { 'A' };
        let tampered: String = chars.into_iter().collect();
        assert_eq!(verify_with(&tampered, &[pk]), Err(KeyError::Signature));
    }

    #[test]
    fn another_signer_is_not_trusted_but_rotation_is() {
        let sk = test_key();
        let other = signing_key(&[8u8; 32]);
        let key = issue(&sk, [9; 8], day());
        assert_eq!(
            verify_with(&key, &[public_key(&other)]),
            Err(KeyError::Signature)
        );
        assert!(verify_with(&key, &[public_key(&other), public_key(&sk)]).is_ok());
    }

    #[test]
    fn garbage_and_unknown_versions_are_named() {
        assert_eq!(verify("hello"), Err(KeyError::Format));
        assert_eq!(verify(""), Err(KeyError::Format));
        let mut bytes = vec![2u8];
        bytes.extend_from_slice(&[0u8; KEY_LEN - 1]);
        assert_eq!(verify(&format_key(&bytes)), Err(KeyError::Version(2)));
    }

    #[test]
    fn a_key_from_an_unknown_signer_is_refused_by_the_build() {
        let key = issue(&test_key(), [9; 8], day());
        assert_eq!(verify(&key), Err(KeyError::Signature));
    }
}
