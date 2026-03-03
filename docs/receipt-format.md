# Execution Receipt v0 Specification

## Overview

An **Execution Receipt** is the fundamental output of a opend node. It is a signed, verifiable document that attests to the execution of an AI task, including what happened (trace), what it cost (cost attestation), and who executed it (node signature).

Receipts serve as the "transactions" of the opend execution layer. The node (Layer 2) produces and stores receipts locally. An external batch aggregator (Layer 1) collects receipts from nodes via `opend_getReceipts` and anchors their Merkle roots to L1 for verifiability.

## Receipt Structure

### ExecutionReceipt

| Field | Type | Description |
|-------|------|-------------|
| `version` | `u8` | Receipt format version (currently `1`) |
| `task_id` | `[u8; 32]` | Unique task identifier (keccak256) |
| `task_spec_hash` | `[u8; 32]` | Canonical hash of the task specification |
| `policy_hash` | `[u8; 32]` | Canonical hash of the agent's policy config |
| `result_hash` | `[u8; 32]` | Canonical hash of the execution result |
| `trace_root` | `[u8; 32]` | Merkle root of all trace entry hashes |
| `trace_count` | `u32` | Number of trace entries |
| `cost_attestation` | `CostAttestation` | Detailed cost breakdown |
| `started_at` | `u64` | Execution start (Unix ms) |
| `finished_at` | `u64` | Execution end (Unix ms) |
| `node_id` | `[u8; 20]` | Executing node's ID (first 20 bytes of keccak256(pubkey)) |

### SignedReceipt

| Field | Type | Description |
|-------|------|-------------|
| `receipt` | `ExecutionReceipt` | The receipt data |
| `receipt_hash` | `[u8; 32]` | Canonical hash of the receipt |
| `node_sig` | `[u8; 65]` | secp256k1 ECDSA signature (r ‖ s ‖ v) |

## Canonical Hashing Algorithm

All hashes in the receipt system use **canonical hashing** to ensure deterministic, cross-implementation compatibility:

1. Serialize the value to JSON with **sorted keys** (recursive)
2. Encode as UTF-8 bytes
3. Compute `keccak256` of the bytes

```
canonical_hash(value) = keccak256(json_sorted_keys(value))
```

This ensures that `{"b":1,"a":2}` and `{"a":2,"b":1}` produce the same hash.

## Merkle Tree Construction

The `trace_root` is computed from the execution trace:

1. Each `TraceEntry` is canonically hashed to produce a 32-byte leaf
2. Leaves are assembled into a binary Merkle tree using SHA-256
3. The root hash is stored in `trace_root`

To prove a specific trace entry was part of an execution:
- Provide the trace entry + Merkle proof
- Verifier recomputes the leaf hash and walks the proof to the root
- Compare against the `trace_root` in the signed receipt

## Trace Entry Format

| Field | Type | Description |
|-------|------|-------------|
| `seq` | `u32` | Sequence number (execution order) |
| `op_type` | `enum` | `ToolCall` or `LlmCall` |
| `name` | `String` | Tool name or model name |
| `input_hash` | `[u8; 32]` | Hash of the input data |
| `output_hash` | `[u8; 32]` | Hash of the output data |
| `timestamp_ms` | `u64` | When this operation occurred |
| `duration_ms` | `u64` | How long it took |
| `status` | `enum` | `Success` or `Error` |

## Signature Verification

To verify a receipt signature:

1. Compute `canonical_hash(receipt)` → `receipt_hash`
2. Verify that `receipt_hash` matches `signed_receipt.receipt_hash`
3. Recover the public key from `(receipt_hash, node_sig)` using secp256k1 ECDSA recovery
4. Derive node ID: `keccak256(pubkey)[12..32]`
5. Verify that the derived node ID matches `receipt.node_id`

## Cost Attestation

| Field | Type | Description |
|-------|------|-------------|
| `total_llm_input_tokens` | `u64` | Total input tokens across all LLM calls |
| `total_llm_output_tokens` | `u64` | Total output tokens across all LLM calls |
| `total_tool_calls` | `u32` | Number of tool invocations |
| `total_compute_ms` | `u64` | Total wall-clock compute time |
| `total_cost_microdollars` | `u64` | Reference cost estimate in microdollars (not authoritative for billing) |
| `model_costs` | `Vec<ModelCost>` | Per-model token breakdown |
| `provider_evidence_hash` | `[u8; 32]` | Hash of provider-specific evidence |

## JSON Serialization

Receipts are serialized as JSON for storage and transport. The `node_sig` field (65 bytes) is hex-encoded:

```json
{
  "receipt": {
    "version": 1,
    "task_id": "2a2a2a...",
    "task_spec_hash": "0101...",
    "result_hash": "abcd...",
    "trace_root": "ef01...",
    "trace_count": 5,
    "cost_attestation": {
      "total_llm_input_tokens": 1500,
      "total_llm_output_tokens": 800,
      "total_tool_calls": 3,
      "total_compute_ms": 4200,
      "total_cost_microdollars": 15000,
      "model_costs": [...]
    },
    "started_at": 1709000000000,
    "finished_at": 1709000004200,
    "node_id": "a1b2c3..."
  },
  "receipt_hash": "deadbeef...",
  "node_sig": "304502..."
}
```
