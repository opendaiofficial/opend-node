# dApp Integration Guide

## Overview

opend-node is an **open execution engine** (Layer 2) — dApps use it as a backend for AI agent workflows. The node provides verifiable execution; dApps provide agent definitions, tools, and LLM credentials with each request.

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

The router handles node selection based on provider type, load balancing, and failover. The RPC interface is identical — the dApp doesn't need to change its code.

---

## End-to-End Examples

All examples use `localhost:4269` for the node and `localhost:8080` for the router. Replace with your actual endpoints and API keys.

### 1. Basic Execution (Any Provider)

Execute a simple task with OpenAI:

```bash
curl -X POST http://localhost:4269/rpc -H 'Content-Type: application/json' -d '{
  "jsonrpc": "2.0", "id": 1,
  "method": "opend_execute",
  "params": {
    "agent": "default",
    "intent": "Say hello",
    "inputs": {},
    "provider": {"provider_type": "openai", "model": "gpt-4o-mini", "api_key": "sk-xxx"}
  }
}'
```

### 2. Execution with Anthropic

Use Claude via the Anthropic provider:

```bash
curl -X POST http://localhost:4269/rpc -H 'Content-Type: application/json' -d '{
  "jsonrpc": "2.0", "id": 1,
  "method": "opend_execute",
  "params": {
    "agent": "default",
    "intent": "Explain quantum computing",
    "inputs": {},
    "provider": {"provider_type": "anthropic", "model": "claude-sonnet-4-20250514", "api_key": "sk-ant-xxx"}
  }
}'
```

### 3. With Inline Skill

Attach a skill definition inline for task-specific behavior:

```bash
curl -X POST http://localhost:4269/rpc -H 'Content-Type: application/json' -d '{
  "jsonrpc": "2.0", "id": 1,
  "method": "opend_execute",
  "params": {
    "agent": "default",
    "intent": "Process this PDF",
    "inputs": {"url": "https://example.com/report.pdf"},
    "provider": {"provider_type": "openai", "model": "gpt-4o", "api_key": "sk-xxx"},
    "skills": [
      {"type": "inline", "skill_md": "---\nname: pdf-processing\ndescription: Extract text from PDFs\n---\n# Steps\n1. Download PDF\n2. Extract text\n3. Return structured data"}
    ]
  }
}'
```

### 4. With MCP Tools + Auth

Use MCP tools with bearer authentication:

```bash
curl -X POST http://localhost:4269/rpc -H 'Content-Type: application/json' -d '{
  "jsonrpc": "2.0", "id": 1,
  "method": "opend_execute",
  "params": {
    "agent": "default",
    "intent": "Search GitHub issues",
    "inputs": {},
    "provider": {"provider_type": "openai", "model": "gpt-4o-mini", "api_key": "sk-xxx"},
    "tools": [
      {"type": "mcp", "endpoint": "https://mcp-github.example.com", "auth": {"type": "bearer", "token": "ghp_xxx"}},
      {"type": "builtin", "name": "opend_kv_store"}
    ]
  }
}'
```

### 5. SSE Streaming

Stream LLM tokens in real time via `/rpc/stream`:

```bash
curl -N -X POST http://localhost:4269/rpc/stream -H 'Content-Type: application/json' -d '{
  "jsonrpc": "2.0", "id": 1,
  "method": "opend_execute",
  "params": {
    "agent": "default",
    "intent": "Write a poem about AI",
    "inputs": {},
    "provider": {"provider_type": "openai", "model": "gpt-4o-mini", "api_key": "sk-xxx"}
  }
}'
```

### 6. Scheduling via Router

Create, list, and delete recurring schedules via the router's JSON-RPC interface. Adding a `schedule` field to `opend_execute` creates a recurring schedule instead of running immediately. The node itself has no scheduling awareness.

```bash
# Create schedule (opend_execute with schedule field)
curl -X POST http://localhost:8080/rpc -H 'Content-Type: application/json' -H 'Authorization: Bearer my-api-key' -d '{
  "jsonrpc": "2.0", "id": 1,
  "method": "opend_execute",
  "params": {
    "intent": "Check system health",
    "provider": {"provider_type": "openai", "model": "gpt-4o-mini", "api_key": "sk-xxx"},
    "schedule": {
      "cron_expr": "0 */6 * * *",
      "overlap_policy": "skip",
      "max_executions": 100
    }
  }
}'

# List schedules
curl -X POST http://localhost:8080/rpc -H 'Content-Type: application/json' -H 'Authorization: Bearer my-api-key' -d '{
  "jsonrpc": "2.0", "id": 2,
  "method": "opend_listSchedules",
  "params": {}
}'

# Delete schedule
curl -X POST http://localhost:8080/rpc -H 'Content-Type: application/json' -H 'Authorization: Bearer my-api-key' -d '{
  "jsonrpc": "2.0", "id": 3,
  "method": "opend_deleteSchedule",
  "params": {"schedule_id": "sched_xxx"}
}'
```

### 7. Query Node Skills

List skills available on the node:

```bash
curl -X POST http://localhost:4269/rpc -H 'Content-Type: application/json' -d '{
  "jsonrpc": "2.0", "id": 1,
  "method": "opend_listSkills"
}'
```

---

## Provider Matrix

| Provider | `provider_type` | Default Base URL | Format |
|----------|-----------------|------------------|--------|
| OpenAI | `openai` | `https://api.openai.com/v1` | OpenAI |
| Anthropic | `anthropic` | `https://api.anthropic.com` | Anthropic |
| Google Gemini | `gemini` | `https://generativelanguage.googleapis.com/v1beta` | Gemini |
| Mistral | `mistral` | `https://api.mistral.ai/v1` | OpenAI-compatible |
| DeepSeek | `deepseek` | `https://api.deepseek.com/v1` | OpenAI-compatible |
| Groq | `groq` | `https://api.groq.com/openai/v1` | OpenAI-compatible |
| Ollama | `ollama` | `http://localhost:11434/v1` | OpenAI-compatible |
| Cohere | `cohere` | `https://api.cohere.ai/compatibility/v1` | OpenAI-compatible |

Override the base URL with `provider.base_url` when using self-hosted or custom endpoints.

---

## Key Concepts for dApps

### Open Execution Model

The node is a generic compute engine. Your dApp controls the agent behavior entirely through the request parameters:

| Field | Purpose |
|-------|---------|
| `tools` | External tools (MCP servers, HTTP APIs, builtins) |
| `skills` | Inline, URL, registry, or named skills |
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
| **MCP** | `{"type": "mcp", "endpoint": "...", "auth": {...}}` | Model Context Protocol server; optional bearer/header/basic auth |
| **HTTP** | `{"type": "http", "endpoint": "...", "name": "..."}` | REST API endpoint |
| **WASM** | `{"type": "wasm", "path": "./tools/hasher.wasm", "allowed_hosts": [], "max_memory_mb": 32}` | WebAssembly tool (Extism sandbox); `allowed_hosts`, `allowed_paths` restrict I/O |
| **Builtin** | `{"type": "builtin", "name": "opend_kv_store"}` | Node-provided builtin tools: `opend_kv_store`, `opend_utils`, `opend_sleep` |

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

The node does not set market prices — that is the responsibility of the coordination layer (Layer 3). Your dApp can use the raw token counts for its own billing logic. See [cost-attestation.md](cost-attestation.md).

---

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

### Pattern 3: Real-time Streaming (SSE)

For token-by-token streaming, use `POST /rpc/stream` with the same JSON-RPC request as `opend_execute`. Returns SSE events: `token`, `done`, `error`.

### Pattern 4: Execution Events (SSE)

For long-running tasks, subscribe to execution events via `GET /subscribe`:

```python
import sseclient

url = "http://opend-node:4269/subscribe"
response = requests.get(url, stream=True)
client = sseclient.SSEClient(response)

for event in client.events():
    print(f"Event: {event.event}, Data: {event.data}")
    # Events: state_change, tool_call, iteration, complete
```

---

## Query Node Capabilities

Before sending requests, you can check what a node supports:

```bash
curl http://localhost:4269/info
```

```json
{
  "node_id": "0xa1b2c3d4...",
  "name": "my-opend-node",
  "version": "0.1.0",
  "allowed_providers": ["openai", "anthropic"],
  "max_policy": {
    "max_llm_calls": 20,
    "max_tool_calls": 50,
    "timeout_secs": 300
  },
  "load": { "queue_depth": 2, "max_workers": 4 }
}
```

---

## Retrieve and Verify Receipts

```bash
curl -X POST http://localhost:4269/rpc -H 'Content-Type: application/json' -d '{
  "jsonrpc": "2.0", "id": 2,
  "method": "opend_receipt",
  "params": {"task_id": "0x..."}
}'
```

To verify a receipt independently:

1. Recompute the `receipt_hash` using canonical hashing (sorted-key JSON + keccak256)
2. Recover the signer's public key from the `node_sig`
3. Derive the node ID and compare with `receipt.node_id`
4. Verify trace entries against the `trace_root` Merkle proof

See [receipt-format.md](receipt-format.md) for the full specification.

---

## SDK Support

Currently, integration is via raw JSON-RPC. Future SDKs planned:
- TypeScript SDK
- Python SDK
- Rust SDK (native)
