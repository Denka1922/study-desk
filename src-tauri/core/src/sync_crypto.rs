//! Keys and sealed messages for sync. Port of desktop/sync/crypto.js.
//! The byte format is fixed by SYNC.md: the page (WebCrypto) and the relay clients must read and write exactly these bytes.

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use hkdf::Hkdf;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::Sha256;

const SALT: &[u8] = b"study-desk-sync-v1";
const AAD: &[u8] = SALT;

#[derive(Debug, thiserror::Error)]
pub enum SyncCryptoError {
    #[error("The secret must be 32 bytes.")]
    BadSecret,
    #[error("Bad encoding.")]
    BadEncoding,
    #[error("Could not read the sync message.")]
    Unreadable,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Keys {
    pub enc_key: [u8; 32],
    /// 32 lowercase hex characters
    pub room: String,
    /// base64url, no padding
    pub token: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Envelope {
    pub v: u8,
    pub i: String,
    pub c: String,
}

pub fn b64url(data: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(data)
}

/// Same strictness as the JS version: only url-safe characters, no padding, and a length that can be valid.
pub fn from_b64url(s: &str) -> Result<Vec<u8>, SyncCryptoError> {
    if !s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') || s.len() % 4 == 1 {
        return Err(SyncCryptoError::BadEncoding);
    }
    URL_SAFE_NO_PAD.decode(s).map_err(|_| SyncCryptoError::BadEncoding)
}

fn hkdf_bytes<const N: usize>(secret: &[u8], info: &str) -> [u8; N] {
    let mut out = [0u8; N];
    Hkdf::<Sha256>::new(Some(SALT), secret)
        .expand(info.as_bytes(), &mut out)
        .expect("HKDF output length is valid");
    out
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn derive_keys(secret: &[u8]) -> Result<Keys, SyncCryptoError> {
    if secret.len() != 32 {
        return Err(SyncCryptoError::BadSecret);
    }
    Ok(Keys {
        enc_key: hkdf_bytes::<32>(secret, "enc"),
        room: hex(&hkdf_bytes::<16>(secret, "room")),
        token: b64url(&hkdf_bytes::<32>(secret, "relay-token")),
    })
}

/// Seal with a given IV (tests) or a fresh random one.
pub fn seal_with_iv(keys: &Keys, obj: &Value, iv: [u8; 12]) -> Envelope {
    let cipher = Aes256Gcm::new_from_slice(&keys.enc_key).expect("32-byte key");
    let plain = serde_json::to_vec(obj).expect("a JSON value always serializes");
    // aes-gcm returns ciphertext followed by the 16-byte tag, the same layout the page uses
    let ct = cipher
        .encrypt(Nonce::from_slice(&iv), Payload { msg: &plain, aad: AAD })
        .expect("encryption does not fail for in-memory data");
    Envelope { v: 1, i: b64url(&iv), c: b64url(&ct) }
}

pub fn seal(keys: &Keys, obj: &Value) -> Envelope {
    let mut iv = [0u8; 12];
    rand::thread_rng().fill_bytes(&mut iv);
    seal_with_iv(keys, obj, iv)
}

/// Every failure gives the same error, so a caller cannot tell a wrong key from damaged data.
pub fn open(keys: &Keys, env: &Envelope) -> Result<Value, SyncCryptoError> {
    if env.v != 1 {
        return Err(SyncCryptoError::Unreadable);
    }
    let iv = from_b64url(&env.i).map_err(|_| SyncCryptoError::Unreadable)?;
    let all = from_b64url(&env.c).map_err(|_| SyncCryptoError::Unreadable)?;
    if iv.len() != 12 || all.len() < 16 {
        return Err(SyncCryptoError::Unreadable);
    }
    let cipher = Aes256Gcm::new_from_slice(&keys.enc_key).map_err(|_| SyncCryptoError::Unreadable)?;
    let plain = cipher
        .decrypt(Nonce::from_slice(&iv), Payload { msg: &all, aad: AAD })
        .map_err(|_| SyncCryptoError::Unreadable)?;
    serde_json::from_slice(&plain).map_err(|_| SyncCryptoError::Unreadable)
}

pub fn random_secret() -> [u8; 32] {
    let mut s = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut s);
    s
}

pub fn random_id() -> String {
    let mut b = [0u8; 8];
    rand::thread_rng().fill_bytes(&mut b);
    hex(&b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    // Vectors produced by the Node implementation (desktop/sync/crypto.js) with
    // secret = bytes 0..31 and iv = bytes 100..111, so Rust and the page stay byte-compatible.
    const ENC_HEX: &str = "909442ab696566fa64107012f950b2688c9c7a8a2eade29d1d81ffa477e45091";
    const ROOM: &str = "b23ef471b1cce42136810fd9ab71c38c";
    const TOKEN: &str = "-IGDF-KpeNBEn89HgTbzojHCpZxJLrx-K3Ym7o8gWWI";
    const IV: &str = "ZGVmZ2hpamtsbW5v";
    const CT: &str = "kQMLtRifvRxvNLf7_iEIbQ_IG8NvbmcNk9mkBeDFlcLpbZKnMzxieOVEZmutTA";

    fn secret() -> Vec<u8> {
        (0u8..32).collect()
    }

    #[test]
    fn keys_match_node() {
        let k = derive_keys(&secret()).unwrap();
        assert_eq!(hex(&k.enc_key), ENC_HEX);
        assert_eq!(k.room, ROOM);
        assert_eq!(k.token, TOKEN);
    }

    #[test]
    fn seal_matches_node_bytes() {
        let k = derive_keys(&secret()).unwrap();
        let iv: [u8; 12] = core::array::from_fn(|i| 100 + i as u8);
        let env = seal_with_iv(&k, &json!({"from": "x", "op": "peek", "t": 1}), iv);
        assert_eq!(env, Envelope { v: 1, i: IV.into(), c: CT.into() });
    }

    #[test]
    fn opens_what_node_sealed() {
        let k = derive_keys(&secret()).unwrap();
        let v = open(&k, &Envelope { v: 1, i: IV.into(), c: CT.into() }).unwrap();
        assert_eq!(v, json!({"from": "x", "op": "peek", "t": 1}));
    }

    #[test]
    fn round_trip_and_fresh_iv() {
        let k = derive_keys(&random_secret()).unwrap();
        let msg = json!({"op": "sync", "doc": {"items": {}}});
        let (a, b) = (seal(&k, &msg), seal(&k, &msg));
        assert_ne!(a.i, b.i);
        assert_eq!(open(&k, &a).unwrap(), msg);
    }

    #[test]
    fn rejects_bad_secret_length() {
        assert!(matches!(derive_keys(&[0u8; 31]), Err(SyncCryptoError::BadSecret)));
        assert!(matches!(derive_keys(&[0u8; 33]), Err(SyncCryptoError::BadSecret)));
    }

    #[test]
    fn rejects_tampering_wrong_key_and_bad_envelopes() {
        let k = derive_keys(&secret()).unwrap();
        let good = Envelope { v: 1, i: IV.into(), c: CT.into() };
        let mut bad = good.clone();
        bad.c.replace_range(0..1, "A");
        assert!(open(&k, &bad).is_err());
        let other = derive_keys(&[7u8; 32]).unwrap();
        assert!(open(&other, &good).is_err());
        assert!(open(&k, &Envelope { v: 2, ..good.clone() }).is_err());
        assert!(open(&k, &Envelope { v: 1, i: "AAAA".into(), c: CT.into() }).is_err());
        assert!(open(&k, &Envelope { v: 1, i: IV.into(), c: "AAAA".into() }).is_err());
        assert!(open(&k, &Envelope { v: 1, i: IV.into(), c: "a+b/".into() }).is_err());
    }

    #[test]
    fn base64url_is_strict() {
        assert!(from_b64url("a=b").is_err());
        assert!(from_b64url("abcde").is_err()); // length % 4 == 1
        assert_eq!(from_b64url("").unwrap(), Vec::<u8>::new());
    }
}
