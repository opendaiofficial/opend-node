use sha3::{Digest, Keccak256};

use crate::identity::NodeIdentity;
use crate::proof::canonical::canonical_hash;
use crate::types::{CostAttestation, ExecutionReceipt, SignedReceipt, TaskId};

pub struct ReceiptBuilder {
    receipt: ExecutionReceipt,
}

impl ReceiptBuilder {
    pub fn new(task_id: &TaskId, node_id: &[u8; 20]) -> Self {
        Self {
            receipt: ExecutionReceipt {
                version: 1,
                task_id: task_id.0,
                task_spec_hash: [0u8; 32],
                policy_hash: [0u8; 32],
                result_hash: [0u8; 32],
                trace_root: [0u8; 32],
                trace_count: 0,
                cost_attestation: CostAttestation {
                    total_llm_input_tokens: 0,
                    total_llm_output_tokens: 0,
                    total_tool_calls: 0,
                    total_compute_ms: 0,
                    total_cost_microdollars: 0,
                    model_costs: Vec::new(),
                    provider_evidence_hash: [0u8; 32],
                },
                started_at: 0,
                finished_at: 0,
                node_id: *node_id,
                receipt_seq: 0,
                prev_receipt_hash: [0u8; 32],
            },
        }
    }

    pub fn task_spec_hash(mut self, hash: [u8; 32]) -> Self {
        self.receipt.task_spec_hash = hash;
        self
    }

    pub fn policy_hash(mut self, hash: [u8; 32]) -> Self {
        self.receipt.policy_hash = hash;
        self
    }

    pub fn result(mut self, result: &serde_json::Value) -> Self {
        let bytes = serde_json::to_vec(result).unwrap_or_default();
        self.receipt.result_hash = Keccak256::digest(&bytes).into();
        self
    }

    pub fn trace(mut self, trace_root: [u8; 32], trace_count: u32) -> Self {
        self.receipt.trace_root = trace_root;
        self.receipt.trace_count = trace_count;
        self
    }

    pub fn cost(mut self, attestation: CostAttestation) -> Self {
        self.receipt.cost_attestation = attestation;
        self
    }

    pub fn timestamps(mut self, started_at: u64, finished_at: u64) -> Self {
        self.receipt.started_at = started_at;
        self.receipt.finished_at = finished_at;
        self
    }

    pub fn chain(mut self, seq: u64, prev_hash: [u8; 32]) -> Self {
        self.receipt.receipt_seq = seq;
        self.receipt.prev_receipt_hash = prev_hash;
        self
    }

    pub fn sign(self, identity: &NodeIdentity) -> anyhow::Result<SignedReceipt> {
        let receipt_hash = canonical_hash(&self.receipt)?;
        let sig = identity.sign(&receipt_hash)?;
        Ok(SignedReceipt {
            receipt: self.receipt,
            receipt_hash,
            node_sig: sig,
        })
    }
}

impl SignedReceipt {
    pub fn verify(&self) -> anyhow::Result<[u8; 20]> {
        let recomputed_hash = canonical_hash(&self.receipt)?;
        if recomputed_hash != self.receipt_hash {
            anyhow::bail!("Receipt hash mismatch");
        }
        NodeIdentity::verify(&self.receipt_hash, &self.node_sig)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use k256::ecdsa::SigningKey;

    #[test]
    fn build_sign_verify_receipt() {
        let key = SigningKey::random(&mut rand::thread_rng());
        let identity = NodeIdentity::from_signing_key(key);
        let task_id = TaskId::new([1u8; 32]);

        let signed = ReceiptBuilder::new(&task_id, identity.node_id())
            .result(&serde_json::json!({"answer": 42}))
            .timestamps(1000, 2000)
            .sign(&identity)
            .unwrap();

        let recovered_id = signed.verify().unwrap();
        assert_eq!(recovered_id, *identity.node_id());
    }
}
