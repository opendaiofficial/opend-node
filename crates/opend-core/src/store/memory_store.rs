use std::collections::HashMap;

use anyhow::Result;
use async_trait::async_trait;

#[derive(Debug, Clone)]
pub struct MemoryEntry {
    pub agent_id: String,
    pub version: u64,
    pub encrypted_blob: Vec<u8>,
    pub blob_hash: [u8; 32],
    pub owner_pubkey: [u8; 33],
    pub owner_signature: [u8; 65],
    pub created_at: String,
}

#[async_trait]
pub trait MemoryStore: Send + Sync {
    async fn put(&self, entry: MemoryEntry) -> Result<()>;
    async fn get_latest(&self, agent_id: &str) -> Result<Option<MemoryEntry>>;
    async fn get_version(&self, agent_id: &str, version: u64) -> Result<Option<MemoryEntry>>;
    async fn list_versions(&self, agent_id: &str) -> Result<Vec<u64>>;
    async fn delete_old(&self, agent_id: &str, keep_latest: usize) -> Result<u64>;
    async fn get_all_versions(&self) -> Result<HashMap<String, u64>>;
}
