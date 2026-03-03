# dApp Integration Guide

## Overview

opend-node is an infrastructure layer (Layer 2) -- dApps use it as an execution backend for AI agent workflows. The node provides verifiable execution; dApps provide the agent definitions, tools, and LLM credentials.

## Integration Modes

### Direct Integration (Development / Solo Mode)

For development, testing, or single-node setups, dApps call the node directly:

```
Your dApp ──RPC──> opend Node ──> Signed Receipt ──> Your dApp
```

This is the simplest setup. No router or coordination layer needed.

### Production Integration (via Router)

In a production network with multiple nodes, dApps go through the coordination layer:

```
Your dApp ──> opend Router (L3) ──> Best Node (L2) ──> Signed Receipt ──> Your dApp
```

The router handles node selection, load balancing, and failover. The RPC interface is identical -- the dApp doesn't need to change its code.

## Step-by-Step Integration

### 1. Configure an Agent Profile

Register your agent in the node's `node.json`:

```json
{
  "agents": {
    "my-dapp-agent": {
      "tools": [
        {"type": "mcp", "endpoint": "http://your-mcp-server:3000"},
        {"type": "http", "endpoint": "https://api.your-dapp.com/search", "name": "search"}
      ],
      "allowed_providers": ["openai", "anthropic"],
      "policy": {
        "max_tool_calls": 30,
        "max_llm_calls": 15,
        "timeout_secs": 180
      }
    }
  }
}
```

### 2. Send Execution Requests

```python
import requests

response = requests.post("http://opend-node:4269/rpc", json={
    "jsonrpc": "2.0",
    "id": 1,
    "method": "opend_execute",
    "params": {
        "agent": "my-dapp-agent",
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
        "idempotency_key": "report-2024-01-15-crypto"
    }
})

result = response.json()
task_id = result["result"]["task_id"]
receipt_hash = result["result"]["receipt_hash"]
```

### 3. Retrieve and Verify Receipts

```python
receipt_resp = requests.post("http://opend-node:4269/rpc", json={
    "jsonrpc": "2.0",
    "id": 2,
    "method": "opend_receipt",
    "params": {"task_id": task_id}
})

receipt = receipt_resp.json()["result"]
```

### 4. Verify the Proof

To verify a receipt independently:

1. Recompute the `receipt_hash` using canonical hashing
2. Recover the signer's public key from the `node_sig`
3. Derive the node ID and compare with `receipt.node_id`
4. Verify trace entries against the `trace_root` Merkle proof

### 5. Query Agent Cost Policy

```python
policy = requests.post("http://opend-node:4269/rpc", json={
    "jsonrpc": "2.0",
    "id": 3,
    "method": "opend_costPolicy",
    "params": {"agent": "my-dapp-agent"}
}).json()

max_llm_calls = policy["result"]["policy"]["max_llm_calls"]
```

The cost policy tells you the resource limits for a given agent. Actual execution costs are reported in the receipt's `CostAttestation` after execution completes.

## Key Concepts for dApps

### API Key Management

**You provide the API key with each request.** The opend node:
- Never stores API keys on disk
- Holds the key in memory only during execution
- Wipes it from memory using `zeroize` when the task completes

This means your dApp controls credential management entirely.

### Idempotency

Include an `idempotency_key` in your requests. If a receipt already exists for that key, the node returns the cached result without re-executing. This is safe for retries.

### Tool Provisioning

Your dApp provides the tools. Options:

| Type | Config | Description |
|------|--------|-------------|
| **MCP** | `{"type": "mcp", "endpoint": "..."}` | Model Context Protocol server |
| **HTTP** | `{"type": "http", "endpoint": "...", "name": "..."}` | REST API endpoint |
| **WASM** | `{"type": "wasm", "path": "..."}` | WebAssembly module |

Tools are resolved when the agent profile is loaded. Your MCP/HTTP servers should be running and accessible from the opend node.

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

Check `error.code` for the category and `error.message` for details.

### Cost Transparency

Every receipt includes a `CostAttestation` with:
- Exact token counts per model
- Number of tool calls
- Compute time
- Reference cost estimate in microdollars

The `CostAttestation` records raw resource usage. The node does not set market prices -- that is the responsibility of the coordination layer (Layer 3). Your dApp can use the raw token counts for its own billing logic.

## Integration Patterns

### Pattern 1: Direct RPC (Development)

Your backend calls the opend node directly:

```
User -> Your Backend -> opend Node -> Receipt -> Your Backend -> User
```

### Pattern 2: Async with Polling

For long-running tasks:

```python
# Submit
result = submit_task(...)
task_id = result["task_id"]

# Poll
while True:
    status = check_status(task_id)
    if status == "completed":
        receipt = get_receipt(task_id)
        break
    time.sleep(1)
```

### Pattern 3: Via Router (Production)

In production, your dApp talks to the router, which selects the best node:

```
User -> Your Backend -> opend Router -> Best Node -> Receipt -> Your Backend -> User
```

The router handles node selection, failover, and load balancing. See [coordination-interface.md](coordination-interface.md) for details.

## SDK Support

Currently, integration is via raw JSON-RPC. Future SDKs planned:
- Python SDK
- TypeScript SDK
- Rust SDK (native)
