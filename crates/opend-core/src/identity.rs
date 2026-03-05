use anyhow::{Context, Result};
use k256::ecdsa::{Signature, SigningKey, VerifyingKey};
use sha3::{Digest, Keccak256};
use std::path::Path;

pub struct NodeIdentity {
    signing_key: SigningKey,
    node_id: [u8; 20],
}

impl NodeIdentity {
    pub fn load_or_generate(key_file: &Path) -> Result<Self> {
        let signing_key = if key_file.exists() {
            let key_bytes = std::fs::read(key_file)
                .with_context(|| format!("Failed to read key file: {}", key_file.display()))?;
            SigningKey::from_bytes((&key_bytes[..]).into()).context("Invalid key bytes")?
        } else {
            let key = SigningKey::random(&mut rand::thread_rng());
            if let Some(parent) = key_file.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(key_file, &key.to_bytes()[..])
                .with_context(|| format!("Failed to write key file: {}", key_file.display()))?;
            key
        };

        let verifying_key = signing_key.verifying_key();
        let pubkey_bytes = verifying_key.to_encoded_point(false);
        let hash = Keccak256::digest(&pubkey_bytes.as_bytes()[1..]);
        let mut node_id = [0u8; 20];
        node_id.copy_from_slice(&hash[12..32]);

        Ok(Self {
            signing_key,
            node_id,
        })
    }

    pub fn from_signing_key(signing_key: SigningKey) -> Self {
        let verifying_key = signing_key.verifying_key();
        let pubkey_bytes = verifying_key.to_encoded_point(false);
        let hash = Keccak256::digest(&pubkey_bytes.as_bytes()[1..]);
        let mut node_id = [0u8; 20];
        node_id.copy_from_slice(&hash[12..32]);
        Self {
            signing_key,
            node_id,
        }
    }

    pub fn node_id(&self) -> &[u8; 20] {
        &self.node_id
    }

    pub fn node_id_hex(&self) -> String {
        self.node_id.iter().map(|b| format!("{b:02x}")).collect()
    }

    /// Convert 20-byte node_id to 32-byte format for on-chain NodeRegistry (left-padded with zeros).
    pub fn node_id_bytes32(&self) -> [u8; 32] {
        let mut out = [0u8; 32];
        out[12..].copy_from_slice(&self.node_id);
        out
    }

    pub fn sign(&self, message_hash: &[u8; 32]) -> Result<[u8; 65]> {
        let (signature, recovery_id) = self
            .signing_key
            .sign_prehash_recoverable(message_hash)
            .map_err(|e| anyhow::anyhow!("Signing failed: {e}"))?;

        let mut sig_bytes = [0u8; 65];
        sig_bytes[..64].copy_from_slice(&signature.to_bytes());
        sig_bytes[64] = recovery_id.to_byte();
        Ok(sig_bytes)
    }

    pub fn verify(message_hash: &[u8; 32], sig: &[u8; 65]) -> Result<[u8; 20]> {
        let signature = Signature::from_bytes((&sig[..64]).into())
            .map_err(|e| anyhow::anyhow!("Invalid signature: {e}"))?;

        let recovery_id = k256::ecdsa::RecoveryId::from_byte(sig[64])
            .ok_or_else(|| anyhow::anyhow!("Invalid recovery id"))?;

        let recovered_key =
            VerifyingKey::recover_from_prehash(message_hash, &signature, recovery_id)
                .map_err(|e| anyhow::anyhow!("Recovery failed: {e}"))?;

        let pubkey_bytes = recovered_key.to_encoded_point(false);
        let hash = Keccak256::digest(&pubkey_bytes.as_bytes()[1..]);
        let mut node_id = [0u8; 20];
        node_id.copy_from_slice(&hash[12..32]);
        Ok(node_id)
    }

    /// Sign a registration/heartbeat message for the router.
    /// Message: keccak256(url || node_id_hex || timestamp_be_bytes)
    pub fn sign_registration(&self, url: &str, timestamp: u64) -> Result<[u8; 65]> {
        let mut data = Vec::new();
        data.extend_from_slice(url.as_bytes());
        data.extend_from_slice(self.node_id_hex().as_bytes());
        data.extend_from_slice(&timestamp.to_be_bytes());
        let hash: [u8; 32] = Keccak256::digest(&data).into();
        self.sign(&hash)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha3::Keccak256;

    #[test]
    fn sign_and_verify_roundtrip() {
        let key = SigningKey::random(&mut rand::thread_rng());
        let identity = NodeIdentity::from_signing_key(key);

        let message = b"test message for signing";
        let hash: [u8; 32] = Keccak256::digest(message).into();

        let sig = identity.sign(&hash).unwrap();
        let recovered_id = NodeIdentity::verify(&hash, &sig).unwrap();
        assert_eq!(recovered_id, *identity.node_id());
    }

    #[test]
    fn node_id_is_deterministic() {
        let key = SigningKey::random(&mut rand::thread_rng());
        let id1 = NodeIdentity::from_signing_key(key.clone());
        let id2 = NodeIdentity::from_signing_key(key);
        assert_eq!(id1.node_id(), id2.node_id());
    }

    #[test]
    fn sign_registration_roundtrip() {
        let key = SigningKey::random(&mut rand::thread_rng());
        let identity = NodeIdentity::from_signing_key(key);

        let url = "http://localhost:4269";
        let timestamp = 1700000000000u64;
        let sig = identity.sign_registration(url, timestamp).unwrap();

        let mut data = Vec::new();
        data.extend_from_slice(url.as_bytes());
        data.extend_from_slice(identity.node_id_hex().as_bytes());
        data.extend_from_slice(&timestamp.to_be_bytes());
        let hash: [u8; 32] = Keccak256::digest(&data).into();

        let recovered_id = NodeIdentity::verify(&hash, &sig).unwrap();
        assert_eq!(recovered_id, *identity.node_id());
    }
}
