use anyhow::{Context, Result};
use async_trait::async_trait;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use sqlx::{Row, SqlitePool};

use super::memory_store::{MemoryEntry, MemoryStore};

pub struct SqliteMemoryStore {
    pool: SqlitePool,
}

impl SqliteMemoryStore {
    pub async fn new(url: &str) -> Result<Self> {
        let options: SqliteConnectOptions = url
            .parse::<SqliteConnectOptions>()
            .context("Invalid SQLite URL")?
            .create_if_missing(true);

        let pool = SqlitePoolOptions::new()
            .max_connections(4)
            .connect_with(options)
            .await
            .context("Failed to connect to SQLite memory store")?;

        sqlx::query(
            "CREATE TABLE IF NOT EXISTS agent_memory (
                agent_id TEXT NOT NULL,
                version INTEGER NOT NULL,
                encrypted_blob BLOB NOT NULL,
                blob_hash BLOB NOT NULL,
                owner_pubkey BLOB NOT NULL,
                owner_signature BLOB NOT NULL,
                created_at TEXT NOT NULL DEFAULT (datetime('now')),
                PRIMARY KEY (agent_id, version)
            )",
        )
        .execute(&pool)
        .await
        .context("Failed to create agent_memory table")?;

        Ok(Self { pool })
    }
}

#[async_trait]
impl MemoryStore for SqliteMemoryStore {
    async fn put(&self, entry: MemoryEntry) -> Result<()> {
        sqlx::query(
            "INSERT OR REPLACE INTO agent_memory
             (agent_id, version, encrypted_blob, blob_hash, owner_pubkey, owner_signature, created_at)
             VALUES (?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&entry.agent_id)
        .bind(entry.version as i64)
        .bind(&entry.encrypted_blob)
        .bind(&entry.blob_hash[..])
        .bind(&entry.owner_pubkey[..])
        .bind(&entry.owner_signature[..])
        .bind(&entry.created_at)
        .execute(&self.pool)
        .await
        .context("Failed to insert memory entry")?;
        Ok(())
    }

    async fn get_latest(&self, agent_id: &str) -> Result<Option<MemoryEntry>> {
        let row = sqlx::query(
            "SELECT agent_id, version, encrypted_blob, blob_hash, owner_pubkey, owner_signature, created_at
             FROM agent_memory WHERE agent_id = ? ORDER BY version DESC LIMIT 1",
        )
        .bind(agent_id)
        .fetch_optional(&self.pool)
        .await
        .context("Failed to fetch latest memory")?;

        match row {
            Some(row) => Ok(Some(row_to_entry(row)?)),
            None => Ok(None),
        }
    }

    async fn get_version(&self, agent_id: &str, version: u64) -> Result<Option<MemoryEntry>> {
        let row = sqlx::query(
            "SELECT agent_id, version, encrypted_blob, blob_hash, owner_pubkey, owner_signature, created_at
             FROM agent_memory WHERE agent_id = ? AND version = ?",
        )
        .bind(agent_id)
        .bind(version as i64)
        .fetch_optional(&self.pool)
        .await
        .context("Failed to fetch memory version")?;

        match row {
            Some(row) => Ok(Some(row_to_entry(row)?)),
            None => Ok(None),
        }
    }

    async fn list_versions(&self, agent_id: &str) -> Result<Vec<u64>> {
        let rows = sqlx::query("SELECT version FROM agent_memory WHERE agent_id = ? ORDER BY version DESC")
            .bind(agent_id)
            .fetch_all(&self.pool)
            .await
            .context("Failed to list memory versions")?;

        Ok(rows.iter().map(|r| r.get::<i64, _>("version") as u64).collect())
    }

    async fn delete_old(&self, agent_id: &str, keep_latest: usize) -> Result<u64> {
        let result = sqlx::query(
            "DELETE FROM agent_memory WHERE agent_id = ? AND version NOT IN
             (SELECT version FROM agent_memory WHERE agent_id = ? ORDER BY version DESC LIMIT ?)",
        )
        .bind(agent_id)
        .bind(agent_id)
        .bind(keep_latest as i64)
        .execute(&self.pool)
        .await
        .context("Failed to delete old memory entries")?;

        Ok(result.rows_affected())
    }

    async fn get_all_versions(&self) -> Result<std::collections::HashMap<String, u64>> {
        let rows = sqlx::query(
            "SELECT agent_id, MAX(version) as max_version FROM agent_memory GROUP BY agent_id",
        )
        .fetch_all(&self.pool)
        .await
        .context("Failed to fetch all memory versions")?;

        let mut map = std::collections::HashMap::new();
        for row in rows {
            let agent_id: String = row.get("agent_id");
            let version = row.get::<i64, _>("max_version") as u64;
            map.insert(agent_id, version);
        }
        Ok(map)
    }
}

fn row_to_entry(row: sqlx::sqlite::SqliteRow) -> Result<MemoryEntry> {
    let blob_hash_vec: Vec<u8> = row.get("blob_hash");
    let mut blob_hash = [0u8; 32];
    let len = blob_hash_vec.len().min(32);
    blob_hash[..len].copy_from_slice(&blob_hash_vec[..len]);

    let pubkey_vec: Vec<u8> = row.get("owner_pubkey");
    let mut owner_pubkey = [0u8; 33];
    let len = pubkey_vec.len().min(33);
    owner_pubkey[..len].copy_from_slice(&pubkey_vec[..len]);

    let sig_vec: Vec<u8> = row.get("owner_signature");
    let mut owner_signature = [0u8; 65];
    let len = sig_vec.len().min(65);
    owner_signature[..len].copy_from_slice(&sig_vec[..len]);

    Ok(MemoryEntry {
        agent_id: row.get("agent_id"),
        version: row.get::<i64, _>("version") as u64,
        encrypted_blob: row.get("encrypted_blob"),
        blob_hash,
        owner_pubkey,
        owner_signature,
        created_at: row.get("created_at"),
    })
}
