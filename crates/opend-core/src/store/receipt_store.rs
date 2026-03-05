use async_trait::async_trait;

use crate::types::{SignedReceipt, TaskId, TraceEntry};

#[async_trait]
pub trait ReceiptStore: Send + Sync {
    async fn insert(&self, receipt: &SignedReceipt, trace: &[TraceEntry]) -> anyhow::Result<()>;
    async fn get(&self, task_id: &TaskId) -> anyhow::Result<Option<SignedReceipt>>;
    async fn get_trace(&self, task_id: &TaskId) -> anyhow::Result<Vec<TraceEntry>>;
    async fn get_unanchored(&self, limit: usize) -> anyhow::Result<Vec<SignedReceipt>>;
    async fn get_recent(&self, limit: usize) -> anyhow::Result<Vec<SignedReceipt>>;
    async fn mark_anchored(&self, task_ids: &[TaskId], batch_id: u64) -> anyhow::Result<()>;
    async fn delete(&self, task_id: &TaskId) -> anyhow::Result<()>;
}

/// In-memory receipt store for testing.
pub struct MemoryReceiptStore {
    receipts: parking_lot::Mutex<Vec<(SignedReceipt, Vec<TraceEntry>, bool)>>,
}

impl MemoryReceiptStore {
    pub fn new() -> Self {
        Self {
            receipts: parking_lot::Mutex::new(Vec::new()),
        }
    }
}

impl Default for MemoryReceiptStore {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl ReceiptStore for MemoryReceiptStore {
    async fn insert(&self, receipt: &SignedReceipt, trace: &[TraceEntry]) -> anyhow::Result<()> {
        self.receipts
            .lock()
            .push((receipt.clone(), trace.to_vec(), false));
        Ok(())
    }

    async fn get(&self, task_id: &TaskId) -> anyhow::Result<Option<SignedReceipt>> {
        Ok(self
            .receipts
            .lock()
            .iter()
            .find(|(r, _, _)| r.receipt.task_id == task_id.0)
            .map(|(r, _, _)| r.clone()))
    }

    async fn get_trace(&self, task_id: &TaskId) -> anyhow::Result<Vec<TraceEntry>> {
        Ok(self
            .receipts
            .lock()
            .iter()
            .find(|(r, _, _)| r.receipt.task_id == task_id.0)
            .map(|(_, t, _)| t.clone())
            .unwrap_or_default())
    }

    async fn get_unanchored(&self, limit: usize) -> anyhow::Result<Vec<SignedReceipt>> {
        Ok(self
            .receipts
            .lock()
            .iter()
            .filter(|(_, _, anchored)| !anchored)
            .take(limit)
            .map(|(r, _, _)| r.clone())
            .collect())
    }

    async fn get_recent(&self, limit: usize) -> anyhow::Result<Vec<SignedReceipt>> {
        let guard = self.receipts.lock();
        Ok(guard
            .iter()
            .rev()
            .take(limit)
            .map(|(r, _, _)| r.clone())
            .collect())
    }

    async fn mark_anchored(&self, task_ids: &[TaskId], _batch_id: u64) -> anyhow::Result<()> {
        let mut guard = self.receipts.lock();
        for (r, _, anchored) in guard.iter_mut() {
            if task_ids.iter().any(|tid| tid.0 == r.receipt.task_id) {
                *anchored = true;
            }
        }
        Ok(())
    }

    async fn delete(&self, task_id: &TaskId) -> anyhow::Result<()> {
        self.receipts
            .lock()
            .retain(|(r, _, _)| r.receipt.task_id != task_id.0);
        Ok(())
    }
}
