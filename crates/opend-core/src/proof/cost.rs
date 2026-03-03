use parking_lot::Mutex;
use sha3::{Digest, Keccak256};
use std::time::Instant;

use crate::types::{CostAttestation, ModelCost};

/// Records raw execution costs (token usage, tool calls, compute time) during task execution.
///
/// This is a **Layer 2 (node) concern**: the node attests to what resources it actually consumed.
/// The node does NOT determine market prices or fee schedules -- that is the responsibility of
/// the coordination layer (Layer 3: router/fee market). The `CostAttestation` produced here
/// contains verifiable raw data that the coordination layer can use for billing and settlement.
pub struct CostAttestor {
    inner: Mutex<CostAttestorInner>,
}

struct CostAttestorInner {
    start_time: Instant,
    total_input_tokens: u64,
    total_output_tokens: u64,
    total_tool_calls: u32,
    model_costs: Vec<ModelCostAccumulator>,
}

struct ModelCostAccumulator {
    model: String,
    input_tokens: u64,
    output_tokens: u64,
}

impl CostAttestor {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(CostAttestorInner {
                start_time: Instant::now(),
                total_input_tokens: 0,
                total_output_tokens: 0,
                total_tool_calls: 0,
                model_costs: Vec::new(),
            }),
        }
    }

    /// Record token usage from a single LLM call. Accumulates per-model statistics.
    pub fn record_llm_call(&self, model: &str, input_tokens: u64, output_tokens: u64) {
        let mut inner = self.inner.lock();
        inner.total_input_tokens += input_tokens;
        inner.total_output_tokens += output_tokens;

        if let Some(mc) = inner.model_costs.iter_mut().find(|m| m.model == model) {
            mc.input_tokens += input_tokens;
            mc.output_tokens += output_tokens;
        } else {
            inner.model_costs.push(ModelCostAccumulator {
                model: model.to_string(),
                input_tokens,
                output_tokens,
            });
        }
    }

    pub fn record_tool_call(&self) {
        let mut inner = self.inner.lock();
        inner.total_tool_calls += 1;
    }

    /// Produce the final `CostAttestation` containing raw resource usage and a tamper-evident
    /// evidence hash. The `cost_microdollars` fields use reference pricing (see
    /// `estimate_cost_microdollars`) and should not be used for billing.
    pub fn finalize(&self) -> CostAttestation {
        let inner = self.inner.lock();
        let compute_ms = inner.start_time.elapsed().as_millis() as u64;

        let model_costs: Vec<ModelCost> = inner
            .model_costs
            .iter()
            .map(|mc| {
                let cost_micro =
                    estimate_cost_microdollars(&mc.model, mc.input_tokens, mc.output_tokens);
                ModelCost {
                    model: mc.model.clone(),
                    input_tokens: mc.input_tokens,
                    output_tokens: mc.output_tokens,
                    cost_microdollars: cost_micro,
                }
            })
            .collect();

        let total_cost: u64 = model_costs.iter().map(|m| m.cost_microdollars).sum();

        let evidence = format!(
            "{}:{}:{}:{}",
            inner.total_input_tokens, inner.total_output_tokens, inner.total_tool_calls, compute_ms
        );
        let evidence_hash: [u8; 32] = Keccak256::digest(evidence.as_bytes()).into();

        CostAttestation {
            total_llm_input_tokens: inner.total_input_tokens,
            total_llm_output_tokens: inner.total_output_tokens,
            total_tool_calls: inner.total_tool_calls,
            total_compute_ms: compute_ms,
            total_cost_microdollars: total_cost,
            model_costs,
            provider_evidence_hash: evidence_hash,
        }
    }
}

impl Default for CostAttestor {
    fn default() -> Self {
        Self::new()
    }
}

/// Reference implementation for estimating cost in microdollars based on approximate provider
/// pricing. In production, actual pricing is determined by the fee market in the coordination
/// layer (Layer 3), not by the node. This function provides a rough estimate for receipts and
/// is NOT authoritative for billing purposes.
fn estimate_cost_microdollars(model: &str, input_tokens: u64, output_tokens: u64) -> u64 {
    let (input_per_m, output_per_m) = match model {
        m if m.contains("gpt-4o") => (2_500_000, 10_000_000),
        m if m.contains("gpt-4") => (30_000_000, 60_000_000),
        m if m.contains("gpt-3.5") => (500_000, 1_500_000),
        m if m.contains("claude-3-opus") => (15_000_000, 75_000_000),
        m if m.contains("claude") => (3_000_000, 15_000_000),
        m if m.contains("gemini") => (1_250_000, 5_000_000),
        _ => (1_000_000, 3_000_000),
    };

    let input_cost = (input_tokens as u128 * input_per_m) / 1_000_000;
    let output_cost = (output_tokens as u128 * output_per_m) / 1_000_000;
    (input_cost + output_cost) as u64
}
