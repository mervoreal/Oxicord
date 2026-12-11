//! Passphrase-encrypted local state for MLS devices.
//!
//! Argon2id derives a 256-bit key from the passphrase and a fresh salt;
//! ChaCha20-Poly1305 seals the serialized device state. There is no
//! plaintext fallback.

use argon2::Argon2;
use chacha20poly1305::{
    ChaCha20Poly1305, Key, Nonce,
    aead::{Aead, KeyInit},
};

use crate::MlsError;

const MAGIC: &[u8; 4] = b"OXV1";
const SALT_LEN: usize = 16;
const NONCE_LEN: usize = 12;

fn derive(passphrase: &str, salt: &[u8]) -> Result<[u8; 32], MlsError> {
    let mut key = [0u8; 32];
    Argon2::default()
        .hash_password_into(passphrase.as_bytes(), salt, &mut key)
        .map_err(|error| MlsError(format!("key derivation: {error}")))?;
    Ok(key)
}

pub fn seal(passphrase: &str, plaintext: &[u8]) -> Result<Vec<u8>, MlsError> {
    if passphrase.len() < 8 {
        return Err(MlsError("vault passphrase must be at least 8 characters".into()));
    }
    let mut salt = [0u8; SALT_LEN];
    let mut nonce = [0u8; NONCE_LEN];
    getrandom::fill(&mut salt).map_err(|error| MlsError(error.to_string()))?;
    getrandom::fill(&mut nonce).map_err(|error| MlsError(error.to_string()))?;
    let key = derive(passphrase, &salt)?;
    let cipher = ChaCha20Poly1305::new(Key::from_slice(&key));
    let ciphertext = cipher
        .encrypt(Nonce::from_slice(&nonce), plaintext)
        .map_err(|_| MlsError("vault encryption failed".into()))?;
    let mut out = Vec::with_capacity(MAGIC.len() + SALT_LEN + NONCE_LEN + ciphertext.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&salt);
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&ciphertext);
    Ok(out)
}

pub fn open(passphrase: &str, sealed: &[u8]) -> Result<Vec<u8>, MlsError> {
    if sealed.len() < MAGIC.len() + SALT_LEN + NONCE_LEN + 16 {
        return Err(MlsError("vault is truncated".into()));
    }
    if &sealed[..MAGIC.len()] != MAGIC {
        return Err(MlsError("unrecognized vault format".into()));
    }
    let salt_start = MAGIC.len();
    let nonce_start = salt_start + SALT_LEN;
    let ciphertext_start = nonce_start + NONCE_LEN;
    let key = derive(passphrase, &sealed[salt_start..nonce_start])?;
    let cipher = ChaCha20Poly1305::new(Key::from_slice(&key));
    cipher
        .decrypt(
            Nonce::from_slice(&sealed[nonce_start..ciphertext_start]),
            &sealed[ciphertext_start..],
        )
        .map_err(|_| MlsError("wrong passphrase or corrupted vault".into()))
}
