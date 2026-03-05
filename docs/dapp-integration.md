# dApp Integration Guide

## Overview

opend-node is an **open execution engine** (Layer 2) -- dApps use it as a backend for AI agent workflows. The node provides verifiable execution; dApps provide agent definitions, tools, and LLM credentials with each request.

There is no need to pre-register agents on the node. The node operator only configures a resource ceiling (`allowed_providers`, `max_policy`), and dApps send full agent definitions inline.

## Integration Modes

### Standalone Mode (Development / Single Node)

For development, testing, or single-node setups, dApps call the node directly:

```
Your dApp ──RPC──> opend Node ──> Signed Receipt ──> Your dApp
```

No router or coordination layer needed. The RPC interface is the same in both modes.

### Network Mode (Production)

In a production network with multiple nodes, dApps go through the coordination layer:

```
Your dApp ──> opend Router (L3) ──> Best Node (L2) ──> Signed Receipt ──> Your dApp
```

The router handles node selection based on provider type, load balancing, and failover. The RPC interface is identical -- the dApp doesn't need to change its code.

## Step-by-Step Integration

### 1. Send an Execution Request

dApps send the full agent definition inline with each request:

```python
import requests

response = requests.post("http://opend-node:4269/rpc", json={
    "jsonrpc": "2.0",
    "id": 1,
    "method": "opend_execute",
    "params": {
        "agent": "market-analyst",
        "intent": "Analyze the latest market data and generate a report",
        "inputs": {
            "market": "crypto",
            "timeframe": "24h"
        },
        "provider": {
            "provider_type": "openai",
            "model": "gpt-4o",
            "api_key": "sk-your-api-key"
        },
        "tools": [
            {"type": "http", "endpoint": "https://api.your-dapp.com/market-data", "name": "get_market_data"},
            {"type": "mcp", "endpoint": "http://your-mcp-server:3000"}
        ],
        "policy": {
            "max_llm_calls": 15,
            "max_tool_calls": 30,
            "timeout_secs": 180
        },
        "system_prompt": "You are a crypto market analyst. Use available tools to gather data and produce reports.",
        "temperature": 0.3,
        "idempotency_key": "report-2025-01-15-crypto"
    }
})

result = response.json()
task_id = result["result"]["task_id"]
receipt_hash = result["result"]["receipt_hash"]
```

### 2. Retrieve and Verify Receipts

```python
receipt_resp = requests.post("http://opend-node:4269/rpc", json={
    "jsonrpc": "2.0",
    "id": 2,
    "method": "opend_receipt",
    "params": {"task_id": task_id}
})

receipt = receipt_resp.json()["result"]
```

### 3. Verify the Proof

To verify a receipt independently:

1. Recompute the `receipt_hash` using canonical hashing (sorted-key JSON + keccak256)
2. Recover the signer's public key from the `node_sig`
3. Derive the node ID and compare with `receipt.node_id`
4. Verify trace entries against the `trace_root` Merkle proof

See [receipt-format.md](receipt-format.md) for the full specification.

### 4. Query Node Capabilities

Before sending requests, you can check what a node supports:

```python
info = requests.get("http://opend-node:4269/info").json()

# What providers does this node accept?
print(info["allowed_providers"])  # ["openai", "anthropic"]

# What are the maximum resource limits?
print(info["max_policy"])  # {"max_llm_calls": 20, "max_tool_calls": 50, ...}
```

## Key Concepts for dApps

### Open Execution Model

The node is a generic compute engine. Your dApp controls the agent behavior entirely through the request parameters:

| Field | Purpose |
|-------|---------|
| `tools` | What external tools the agent can use (MCP servers, HTTP APIs) |
| `policy` | Resource limits (capped by node's ceiling) |
| `system_prompt` | LLM system prompt defining agent behavior |
| `temperature` | LLM sampling temperature |
| `memory` | Memory strategy configuration |

The node operator only sets `allowed_providers` (which LLM backends the node will call) and `max_policy` (resource ceiling).

### API Key Management

**You provide the API key with each request.** The opend node:
- Never stores API keys on disk
- Holds the key in memory only during execution
- Wipes it from memory using `zeroize` when the task completes

Your dApp controls credential management entirely.

### Policy Ceiling

Your request's `policy` values are capped by the node's `max_policy`:

```
effective_max_llm_calls  = min(request.max_llm_calls,  node.max_policy.max_llm_calls)
effective_max_tool_calls = min(request.max_tool_calls,  node.max_policy.max_tool_calls)
effective_timeout_secs   = min(request.timeout_secs,    node.max_policy.timeout_secs)
```

If you omit `policy` from the request, the node's defaults apply.

### Provider Validation

If the node's `allowed_providers` is non-empty, your request's `provider.provider_type` must be in that list. If not, the request is rejected with error code `-32003`.

If `allowed_providers` is empty, any provider is accepted.

### Idempotency

Include an `idempotency_key` in your requests. If a receipt already exists for that key, the node returns the cached result without re-executing. This is safe for retries.

### Tool Provisioning

Your dApp provides the tools via the `tools` field:

| Type | Config | Description |
|------|--------|-------------|
| **MCP** | `{"type": "mcp", "endpoint": "..."}` | Model Context Protocol server |
| **HTTP** | `{"type": "http", "endpoint": "...", "name": "..."}` | REST API endpoint |

Tools are resolved when the request is processed. Your MCP/HTTP servers must be running and accessible from the opend node.

### Error Handling

The node returns structured errors:

```json
{
  "error": {
    "code": -32000,
    "message": "Execution failed: Budget exceeded: max_llm_calls=10"
  }
}
```

| Code | Meaning |
|------|---------|
| `-32000` | Execution failed |
| `-32001` | Resource not found |
| `-32003` | Provider not allowed |
| `-32004` | Node is halted |
| `-32005` | Agent is frozen |

### Cost Transparency

Every receipt includes a `CostAttestation` with:
- Exact token counts per model
- Number of tool calls
- Compute time
- Reference cost estimate in microdollars

The node does not set market prices -- that is the responsibility of the coordination layer (Layer 3). Your dApp can use the raw token counts for its own billing logic. See [cost-attestation.md](cost-attestation.md).

## Integration Patterns

### Pattern 1: Direct RPC (Standalone)

Your backend calls the opend node directly:

```
User -> Your Backend -> opend Node -> Receipt -> Your Backend -> User
```

### Pattern 2: Via Router (Production)

In production, your dApp talks to the router, which selects the best node:

```
User -> Your Backend -> opend Router -> Best Node -> Receipt -> Your Backend -> User
```

The router handles node selection based on provider support, load, and reputation. See the [coordination interface](../../docs/coordination-interface.md) for details.

### Pattern 3: Real-time Events (SSE)

For long-running tasks, subscribe to execution events:

```python
import sseclient

url = "http://opend-node:4269/subscribe"
response = requests.get(url, stream=True)
client = sseclient.SSEClient(response)

for event in client.events():
    print(f"Event: {event.event}, Data: {event.data}")
    # Events: state_change, tool_call, iteration, complete
```

## SDK Support

Currently, integration is via raw JSON-RPC. Future SDKs planned:
- TypeScript SDK
- Python SDK
- Rust SDK (native)
