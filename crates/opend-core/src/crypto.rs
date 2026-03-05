use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use anyhow::{Context, Result};
use hkdf::Hkdf;
use k256::ecdsa::{Signature, VerifyingKey};
use sha2::Sha256;
use zeroize::Zeroize;

const NONCE_LEN: usize = 12;
const KEY_LEN: usize = 32;

/// Encrypt plaintext with AES-256-GCM using a key derived from `raw_key` via HKDF.
/// Returns `nonce || ciphertext` (12 + N bytes).
pub fn encrypt_aes256gcm(plaintext: &[u8], raw_key: &[u8]) -> Result<Vec<u8>> {
    let mut derived = derive_key(raw_key)?;
    let cipher =
        Aes256Gcm::new_from_slice(&derived).context("Failed to create AES-256-GCM cipher")?;
    derived.zeroize();

    let nonce_bytes: [u8; NONCE_LEN] = rand::random();
    let nonce = Nonce::from(nonce_bytes);

    let ciphertext = cipher
        .encrypt(&nonce, plaintext)
        .map_err(|e| anyhow::anyhow!("Encryption failed: {e}"))?;

    let mut result = Vec::with_capacity(NONCE_LEN + ciphertext.len());
    result.extend_from_slice(&nonce_bytes);
    result.extend_from_slice(&ciphertext);
    Ok(result)
}

/// Decrypt `nonce || ciphertext` with AES-256-GCM using a key derived from `raw_key` via HKDF.
pub fn decrypt_aes256gcm(encrypted: &[u8], raw_key: &[u8]) -> Result<Vec<u8>> {
    if encrypted.len() < NONCE_LEN + 16 {
        anyhow::bail!("Encrypted data too short");
    }

    let mut derived = derive_key(raw_key)?;
    let cipher =
        Aes256Gcm::new_from_slice(&derived).context("Failed to create AES-256-GCM cipher")?;
    derived.zeroize();

    let mut nonce_arr = [0u8; NONCE_LEN];
    nonce_arr.copy_from_slice(&encrypted[..NONCE_LEN]);
    let nonce = Nonce::from(nonce_arr);
    let plaintext = cipher
        .decrypt(&nonce, &encrypted[NONCE_LEN..])
        .map_err(|e| anyhow::anyhow!("Decryption failed (tampered data?): {e}"))?;

    Ok(plaintext)
}

fn derive_key(raw_key: &[u8]) -> Result<[u8; KEY_LEN]> {
    let hk = Hkdf::<Sha256>::new(None, raw_key);
    let mut okm = [0u8; KEY_LEN];
    hk.expand(b"opend-memory-v1", &mut okm)
        .map_err(|e| anyhow::anyhow!("HKDF expand failed: {e}"))?;
    Ok(okm)
}

/// Verify an owner signature over `(agent_id || version || blob_hash)`.
/// The signature must be a 65-byte recoverable secp256k1 signature.
pub fn verify_memory_signature(
    agent_id: &str,
    version: u64,
    blob_hash: &[u8; 32],
    signature: &[u8; 65],
    expected_pubkey: &[u8; 33],
) -> Result<bool> {
    let message_hash = memory_sign_hash(agent_id, version, blob_hash);

    let sig = Signature::from_bytes((&signature[..64]).into())
        .map_err(|e| anyhow::anyhow!("Invalid signature: {e}"))?;

    let recovery_id = k256::ecdsa::RecoveryId::from_byte(signature[64])
        .ok_or_else(|| anyhow::anyhow!("Invalid recovery id"))?;

    let recovered_key = VerifyingKey::recover_from_prehash(&message_hash, &sig, recovery_id)
        .map_err(|e| anyhow::anyhow!("Recovery failed: {e}"))?;

    let recovered_compressed = recovered_key.to_encoded_point(true);
    Ok(recovered_compressed.as_bytes() == expected_pubkey)
}

/// Compute the hash that the owner signs: SHA-256(agent_id || version || blob_hash).
pub fn memory_sign_hash(agent_id: &str, version: u64, blob_hash: &[u8; 32]) -> [u8; 32] {
    use sha2::Digest;
    let mut hasher = Sha256::new();
    hasher.update(agent_id.as_bytes());
    hasher.update(version.to_be_bytes());
    hasher.update(blob_hash);
    hasher.finalize().into()
}

/// Compute SHA-256 hash of data.
pub fn sha256(data: &[u8]) -> [u8; 32] {
    use sha2::Digest;
    Sha256::digest(data).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encrypt_decrypt_roundtrip() {
        let plaintext = b"hello encrypted world";
        let key = b"my-secret-session-key-here-1234!";

        let encrypted = encrypt_aes256gcm(plaintext, key).unwrap();
        assert_ne!(&encrypted, plaintext);
        assert!(encrypted.len() > plaintext.len());

        let decrypted = decrypt_aes256gcm(&encrypted, key).unwrap();
        assert_eq!(decrypted, plaintext);
    }

    #[test]
    fn wrong_key_fails_decrypt() {
        let plaintext = b"secret data";
        let key1 = b"correct-key-for-encryption-12345";
        let key2 = b"wrong-key-for-decryption-123456!";

        let encrypted = encrypt_aes256gcm(plaintext, key1).unwrap();
        let result = decrypt_aes256gcm(&encrypted, key2);
        assert!(result.is_err());
    }

    #[test]
    fn tampered_data_fails_decrypt() {
        let plaintext = b"important data";
        let key = b"my-key-for-tamper-test-here-1234";

        let mut encrypted = encrypt_aes256gcm(plaintext, key).unwrap();
        let last = encrypted.len() - 1;
        encrypted[last] ^= 0xFF;

        let result = decrypt_aes256gcm(&encrypted, key);
        assert!(result.is_err());
    }

    #[test]
    fn sha256_deterministic() {
        let h1 = sha256(b"test");
        let h2 = sha256(b"test");
        assert_eq!(h1, h2);
        assert_ne!(sha256(b"test"), sha256(b"other"));
    }
}
