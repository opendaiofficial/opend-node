use parking_lot::Mutex;
use sha3::{Digest, Keccak256};
use std::time::Instant;

use crate::types::{OpStatus, OpType, TraceEntry};

pub struct ExecutionTracer {
    entries: Mutex<Vec<TraceEntry>>,
    start_time: Instant,
}

impl ExecutionTracer {
    pub fn new() -> Self {
        Self {
            entries: Mutex::new(Vec::new()),
            start_time: Instant::now(),
        }
    }

    pub fn record_tool_call(
        &self,
        name: &str,
        input: &serde_json::Value,
        output: &str,
        success: bool,
        duration_ms: u64,
    ) {
        let input_hash: [u8; 32] =
            Keccak256::digest(serde_json::to_string(input).unwrap_or_default().as_bytes()).into();
        let output_hash: [u8; 32] = Keccak256::digest(output.as_bytes()).into();

        let mut entries = self.entries.lock();
        let seq = entries.len() as u32;
        entries.push(TraceEntry {
            seq,
            op_type: OpType::ToolCall,
            name: name.to_string(),
            input_hash,
            output_hash,
            timestamp_ms: self.start_time.elapsed().as_millis() as u64,
            duration_ms,
            status: if success {
                OpStatus::Success
            } else {
                OpStatus::Error
            },
        });
    }

    pub fn record_llm_call(
        &self,
        model: &str,
        input_tokens: u64,
        _output_tokens: u64,
        response_text: &str,
        duration_ms: u64,
    ) {
        self.record_llm_call_with_evidence(
            model,
            input_tokens,
            _output_tokens,
            response_text,
            duration_ms,
            None,
            None,
        )
    }

    /// Extended LLM call recording with provider evidence for P6 proof enhancements.
    #[allow(clippy::too_many_arguments)]
    pub fn record_llm_call_with_evidence(
        &self,
        model: &str,
        _input_tokens: u64,
        _output_tokens: u64,
        response_text: &str,
        duration_ms: u64,
        messages_hash: Option<[u8; 32]>,
        provider_request_id: Option<&str>,
    ) {
        let input_hash: [u8; 32] =
            messages_hash.unwrap_or_else(|| Keccak256::digest(response_text.as_bytes()).into());

        let mut output_data = response_text.to_string();
        if let Some(req_id) = provider_request_id {
            output_data.push_str(req_id);
        }
        let output_hash: [u8; 32] = Keccak256::digest(output_data.as_bytes()).into();

        let mut entries = self.entries.lock();
        let seq = entries.len() as u32;
        entries.push(TraceEntry {
            seq,
            op_type: OpType::LlmCall,
            name: model.to_string(),
            input_hash,
            output_hash,
            timestamp_ms: self.start_time.elapsed().as_millis() as u64,
            duration_ms,
            status: OpStatus::Success,
        });
    }

    pub fn finalize(&self) -> Vec<TraceEntry> {
        self.entries.lock().clone()
    }

    pub fn trace_hashes(&self) -> Vec<[u8; 32]> {
        let entries = self.entries.lock();
        entries
            .iter()
            .map(|e| {
                let data = format!(
                    "{}:{}:{:?}:{:?}",
                    e.seq, e.name, e.input_hash, e.output_hash
                );
                Keccak256::digest(data.as_bytes()).into()
            })
            .collect()
    }
}

impl Default for ExecutionTracer {
    fn default() -> Self {
        Self::new()
    }
}
