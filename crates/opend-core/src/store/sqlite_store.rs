use async_trait::async_trait;
use sqlx::{Pool, Sqlite, SqlitePool};

use crate::types::{SignedReceipt, TaskId, TraceEntry};

use super::receipt_store::ReceiptStore;

pub struct SqliteReceiptStore {
    pool: Pool<Sqlite>,
}

impl SqliteReceiptStore {
    pub async fn new(database_url: &str) -> anyhow::Result<Self> {
        let opts = database_url
            .parse::<sqlx::sqlite::SqliteConnectOptions>()?
            .create_if_missing(true);
        let pool = SqlitePool::connect_with(opts).await?;
        let store = Self { pool };
        store.migrate().await?;
        Ok(store)
    }

    async fn migrate(&self) -> anyhow::Result<()> {
        sqlx::query(
            "CREATE TABLE IF NOT EXISTS receipts (
                task_id TEXT PRIMARY KEY,
                receipt_json TEXT NOT NULL,
                anchored INTEGER NOT NULL DEFAULT 0,
                batch_id INTEGER,
                created_at TEXT NOT NULL DEFAULT (datetime('now'))
            )",
        )
        .execute(&self.pool)
        .await?;

        sqlx::query(
            "CREATE TABLE IF NOT EXISTS traces (
                task_id TEXT PRIMARY KEY,
                trace_json TEXT NOT NULL,
                created_at TEXT NOT NULL DEFAULT (datetime('now'))
            )",
        )
        .execute(&self.pool)
        .await?;

        Ok(())
    }
}

#[async_trait]
impl ReceiptStore for SqliteReceiptStore {
    async fn insert(&self, receipt: &SignedReceipt, trace: &[TraceEntry]) -> anyhow::Result<()> {
        let task_id_hex = hex_encode(&receipt.receipt.task_id);
        let receipt_json = serde_json::to_string(receipt)?;
        let trace_json = serde_json::to_string(trace)?;

        sqlx::query("INSERT OR REPLACE INTO receipts (task_id, receipt_json) VALUES (?, ?)")
            .bind(&task_id_hex)
            .bind(&receipt_json)
            .execute(&self.pool)
            .await?;

        sqlx::query("INSERT OR REPLACE INTO traces (task_id, trace_json) VALUES (?, ?)")
            .bind(&task_id_hex)
            .bind(&trace_json)
            .execute(&self.pool)
            .await?;

        Ok(())
    }

    async fn get(&self, task_id: &TaskId) -> anyhow::Result<Option<SignedReceipt>> {
        let hex = hex_encode(&task_id.0);
        let row: Option<(String,)> =
            sqlx::query_as("SELECT receipt_json FROM receipts WHERE task_id = ?")
                .bind(&hex)
                .fetch_optional(&self.pool)
                .await?;

        match row {
            Some((json,)) => Ok(Some(serde_json::from_str(&json)?)),
            None => Ok(None),
        }
    }

    async fn get_trace(&self, task_id: &TaskId) -> anyhow::Result<Vec<TraceEntry>> {
        let hex = hex_encode(&task_id.0);
        let row: Option<(String,)> =
            sqlx::query_as("SELECT trace_json FROM traces WHERE task_id = ?")
                .bind(&hex)
                .fetch_optional(&self.pool)
                .await?;

        match row {
            Some((json,)) => Ok(serde_json::from_str(&json)?),
            None => Ok(Vec::new()),
        }
    }

    async fn get_unanchored(&self, limit: usize) -> anyhow::Result<Vec<SignedReceipt>> {
        let rows: Vec<(String,)> =
            sqlx::query_as("SELECT receipt_json FROM receipts WHERE anchored = 0 LIMIT ?")
                .bind(limit as i64)
                .fetch_all(&self.pool)
                .await?;

        rows.into_iter()
            .map(|(json,)| serde_json::from_str(&json).map_err(Into::into))
            .collect()
    }

    async fn get_recent(&self, limit: usize) -> anyhow::Result<Vec<SignedReceipt>> {
        let rows: Vec<(String,)> =
            sqlx::query_as("SELECT receipt_json FROM receipts ORDER BY rowid DESC LIMIT ?")
                .bind(limit as i64)
                .fetch_all(&self.pool)
                .await?;

        rows.into_iter()
            .map(|(json,)| serde_json::from_str(&json).map_err(Into::into))
            .collect()
    }

    async fn mark_anchored(&self, task_ids: &[TaskId], batch_id: u64) -> anyhow::Result<()> {
        for tid in task_ids {
            let hex = hex_encode(&tid.0);
            sqlx::query("UPDATE receipts SET anchored = 1, batch_id = ? WHERE task_id = ?")
                .bind(batch_id as i64)
                .bind(&hex)
                .execute(&self.pool)
                .await?;
        }
        Ok(())
    }

    async fn delete(&self, task_id: &TaskId) -> anyhow::Result<()> {
        let hex = hex_encode(&task_id.0);
        sqlx::query("DELETE FROM receipts WHERE task_id = ?")
            .bind(&hex)
            .execute(&self.pool)
            .await?;
        sqlx::query("DELETE FROM traces WHERE task_id = ?")
            .bind(&hex)
            .execute(&self.pool)
            .await?;
        Ok(())
    }
}

fn hex_encode(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::*;

    fn sample_receipt() -> SignedReceipt {
        SignedReceipt {
            receipt: ExecutionReceipt {
                version: 1,
                task_id: [1u8; 32],
                task_spec_hash: [2u8; 32],
                policy_hash: [3u8; 32],
                result_hash: [4u8; 32],
                trace_root: [5u8; 32],
                trace_count: 2,
                cost_attestation: CostAttestation {
                    total_llm_input_tokens: 100,
                    total_llm_output_tokens: 50,
                    total_tool_calls: 1,
                    total_compute_ms: 500,
                    total_cost_microdollars: 1000,
                    model_costs: vec![],
                    provider_evidence_hash: [6u8; 32],
                },
                started_at: 1000,
                finished_at: 2000,
                node_id: [7u8; 20],
                receipt_seq: 0,
                prev_receipt_hash: [0u8; 32],
            },
            receipt_hash: [8u8; 32],
            node_sig: [9u8; 65],
        }
    }

    fn sample_traces() -> Vec<TraceEntry> {
        vec![TraceEntry {
            seq: 0,
            op_type: OpType::ToolCall,
            name: "test_tool".into(),
            input_hash: [10u8; 32],
            output_hash: [11u8; 32],
            timestamp_ms: 1000,
            duration_ms: 100,
            status: OpStatus::Success,
        }]
    }

    async fn test_store() -> SqliteReceiptStore {
        SqliteReceiptStore::new("sqlite::memory:").await.unwrap()
    }

    #[tokio::test]
    async fn insert_and_get() {
        let store = test_store().await;
        let receipt = sample_receipt();
        store.insert(&receipt, &sample_traces()).await.unwrap();

        let tid = TaskId::new([1u8; 32]);
        let loaded = store.get(&tid).await.unwrap().unwrap();
        assert_eq!(loaded.receipt.task_id, [1u8; 32]);
    }

    #[tokio::test]
    async fn get_missing_returns_none() {
        let store = test_store().await;
        let tid = TaskId::new([99u8; 32]);
        assert!(store.get(&tid).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn get_trace_roundtrip() {
        let store = test_store().await;
        let receipt = sample_receipt();
        let traces = sample_traces();
        store.insert(&receipt, &traces).await.unwrap();

        let tid = TaskId::new([1u8; 32]);
        let loaded = store.get_trace(&tid).await.unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].name, "test_tool");
    }

    #[tokio::test]
    async fn get_unanchored() {
        let store = test_store().await;
        store
            .insert(&sample_receipt(), &sample_traces())
            .await
            .unwrap();

        let unanchored = store.get_unanchored(10).await.unwrap();
        assert_eq!(unanchored.len(), 1);
    }

    #[tokio::test]
    async fn mark_anchored_excludes_from_unanchored() {
        let store = test_store().await;
        store
            .insert(&sample_receipt(), &sample_traces())
            .await
            .unwrap();

        let tid = TaskId::new([1u8; 32]);
        store.mark_anchored(&[tid], 1).await.unwrap();

        let unanchored = store.get_unanchored(10).await.unwrap();
        assert_eq!(unanchored.len(), 0);
    }

    #[tokio::test]
    async fn delete_removes_receipt_and_trace() {
        let store = test_store().await;
        store
            .insert(&sample_receipt(), &sample_traces())
            .await
            .unwrap();

        let tid = TaskId::new([1u8; 32]);
        store.delete(&tid).await.unwrap();
        assert!(store.get(&tid).await.unwrap().is_none());
        assert!(store.get_trace(&tid).await.unwrap().is_empty());
    }

    fn make_receipt_with_id(id_byte: u8) -> SignedReceipt {
        SignedReceipt {
            receipt: ExecutionReceipt {
                version: 1,
                task_id: [id_byte; 32],
                task_spec_hash: [2u8; 32],
                policy_hash: [3u8; 32],
                result_hash: [4u8; 32],
                trace_root: [5u8; 32],
                trace_count: 1,
                cost_attestation: CostAttestation {
                    total_llm_input_tokens: 100,
                    total_llm_output_tokens: 50,
                    total_tool_calls: 1,
                    total_compute_ms: 500,
                    total_cost_microdollars: 1000,
                    model_costs: vec![],
                    provider_evidence_hash: [6u8; 32],
                },
                started_at: 1000,
                finished_at: 2000,
                node_id: [7u8; 20],
                receipt_seq: 0,
                prev_receipt_hash: [0u8; 32],
            },
            receipt_hash: [id_byte; 32],
            node_sig: [9u8; 65],
        }
    }

    #[tokio::test]
    async fn get_recent_returns_all_regardless_of_anchor_status() {
        let store = test_store().await;

        store.insert(&make_receipt_with_id(1), &[]).await.unwrap();
        store.insert(&make_receipt_with_id(2), &[]).await.unwrap();

        let tid = TaskId::new([1u8; 32]);
        store.mark_anchored(&[tid], 1).await.unwrap();

        let unanchored = store.get_unanchored(10).await.unwrap();
        assert_eq!(unanchored.len(), 1, "get_unanchored should only return unanchored");

        let recent = store.get_recent(10).await.unwrap();
        assert_eq!(recent.len(), 2, "get_recent should return both anchored and unanchored");
    }

    #[tokio::test]
    async fn get_recent_respects_limit() {
        let store = test_store().await;

        for i in 0..10u8 {
            store.insert(&make_receipt_with_id(i + 10), &[]).await.unwrap();
        }

        let recent = store.get_recent(3).await.unwrap();
        assert_eq!(recent.len(), 3);
    }

    #[tokio::test]
    async fn get_recent_ordered_by_created_at_desc() {
        let store = test_store().await;

        store.insert(&make_receipt_with_id(10), &[]).await.unwrap();
        store.insert(&make_receipt_with_id(20), &[]).await.unwrap();
        store.insert(&make_receipt_with_id(30), &[]).await.unwrap();

        let recent = store.get_recent(10).await.unwrap();
        assert_eq!(recent.len(), 3);
        assert_eq!(recent[0].receipt.task_id, [30u8; 32], "newest should be first");
    }
}
