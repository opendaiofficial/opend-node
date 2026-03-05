# opend RPC API Reference

## Transport

- **Protocol**: HTTP POST
- **Endpoint**: `/rpc`
- **Content-Type**: `application/json`
- **Format**: JSON-RPC 2.0

All RPC methods are sent as JSON-RPC 2.0 requests to the `/rpc` endpoint.

## Utility Endpoints

### GET /health

Health check with load metrics. Used by the coordination layer for routing decisions.

**Response:**
```json
{
  "status": "ok",
  "version": "0.1.0",
  "name": "my-opend-node",
  "load": {
    "queue_depth": 2,
    "max_workers": 4
  }
}
```

### GET /info

Node identity, capabilities, and load.

**Response:**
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
  "load": {
    "queue_depth": 2,
    "max_workers": 4
  }
}
```

### GET /metrics

Prometheus metrics endpoint. Returns metrics in Prometheus text format.

### GET /subscribe

Server-Sent Events (SSE) stream of execution events. Event types: `state_change`, `tool_call`, `iteration`, `complete`.

---

## Execution Methods (for dApps)

### opend_execute

Execute a task using an inline agent definition. The node is an open execution engine -- dApps send the full agent definition (tools, policy, system prompt) with each request.

**Request:**
```json
{
  "jsonrpc": "2.0",
  "id": 1,
  "method": "opend_execute",
  "params": {
    "agent": "my-agent",
    "intent": "Summarize this article",
    "inputs": {
      "url": "https://example.com/article"
    },
    "provider": {
      "provider_type": "openai",
      "model": "gpt-4o",
      "api_key": "sk-...",
      "base_url": null
    },
    "tools": [
      {"type": "http", "endpoint": "https://api.example.com/fetch", "name": "fetch_doc"},
      {"type": "mcp", "endpoint": "http://localhost:3000"}
    ],
    "policy": {
      "max_llm_calls": 10,
      "max_tool_calls": 20,
      "timeout_secs": 120
    },
    "system_prompt": "You are a document summarizer.",
    "temperature": 0.7,
    "idempotency_key": "unique-request-id-123"
  }
}
```

**Parameters:**

| Field | Type | Required | Description |
|-------|------|----------|-------------|
| `agent` | string | yes | Agent identifier (for tracking; can be any string) |
| `intent` | string | yes | Natural language description of the task |
| `inputs` | object | yes | Structured inputs for the task |
| `provider.provider_type` | string | yes | LLM provider (`"openai"`, `"anthropic"`) |
| `provider.model` | string | yes | Model name (e.g., `"gpt-4o"`) |
| `provider.api_key` | string | yes | API key (wiped from memory after use) |
| `provider.base_url` | string | no | Custom API endpoint URL |
| `tools` | array | no | Tool definitions (MCP, HTTP) |
| `policy` | object | no | Resource limits (capped by node's `max_policy`) |
| `system_prompt` | string | no | Custom system prompt for the LLM |
| `temperature` | number | no | LLM sampling temperature |
| `memory` | object | no | Memory configuration (strategy, limits) |
| `idempotency_key` | string | no | Deduplication key for retries |
| `memory_key` | string | no | Memory encryption key |
| `memory_signature` | string | no | Memory access signature |
| `memory_owner_pubkey` | string | no | Memory owner public key |

**Policy ceiling**: If the request's policy values exceed the node's `max_policy`, they are capped to the node's ceiling. For example, if you request `max_llm_calls: 100` but the node's ceiling is `20`, the effective limit is `20`.

**Provider validation**: If the node's `allowed_providers` is non-empty and the requested `provider_type` is not in the list, the request is rejected.

**Success Response:**
```json
{
  "jsonrpc": "2.0",
  "id": 1,
  "result": {
    "task_id": "a1b2c3...",
    "result": {
      "text": "The article discusses...",
      "iterations": 3,
      "total_llm_calls": 3,
      "total_tool_calls": 2
    },
    "receipt_hash": "deadbeef..."
  }
}
```

### opend_status

Check the execution status of a task.

**Request:**
```json
{
  "jsonrpc": "2.0",
  "id": 1,
  "method": "opend_status",
  "params": { "task_id": "a1b2c3..." }
}
```

**Response:**
```json
{
  "jsonrpc": "2.0",
  "id": 1,
  "result": { "status": "completed" }
}
```

Status values: `"completed"`, `"not_found"`

### opend_receipt

Retrieve the full signed receipt for a completed task.

**Request:**
```json
{
  "jsonrpc": "2.0",
  "id": 1,
  "method": "opend_receipt",
  "params": { "task_id": "a1b2c3..." }
}
```

**Response:**
```json
{
  "jsonrpc": "2.0",
  "id": 1,
  "result": {
    "receipt": { "..." : "..." },
    "receipt_hash": "...",
    "node_sig": "..."
  }
}
```

### opend_nodeInfo

Get node identity and configuration.

**Request:**
```json
{
  "jsonrpc": "2.0",
  "id": 1,
  "method": "opend_nodeInfo",
  "params": {}
}
```

**Response:**
```json
{
  "jsonrpc": "2.0",
  "id": 1,
  "result": {
    "node_id": "0xa1b2c3...",
    "name": "my-opend-node",
    "version": "0.1.0",
    "allowed_providers": ["openai", "anthropic"],
    "max_policy": {
      "max_llm_calls": 20,
      "max_tool_calls": 50,
      "timeout_secs": 300
    },
    "queue_depth": 0
  }
}
```

### opend_costPolicy

Get the node's resource ceiling. Reports the maximum policy values this node will enforce on any request.

**Request:**
```json
{
  "jsonrpc": "2.0",
  "id": 1,
  "method": "opend_costPolicy",
  "params": {}
}
```

**Response:**
```json
{
  "jsonrpc": "2.0",
  "id": 1,
  "result": {
    "max_policy": {
      "max_llm_calls": 20,
      "max_tool_calls": 50,
      "timeout_secs": 300
    },
    "allowed_providers": ["openai", "anthropic"]
  }
}
```

### opend_cancelTask

Cancel a running task.

**Request:**
```json
{
  "jsonrpc": "2.0",
  "id": 1,
  "method": "opend_cancelTask",
  "params": { "task_id": "a1b2c3..." }
}
```

**Response:**
```json
{
  "jsonrpc": "2.0",
  "id": 1,
  "result": { "cancelled": true }
}
```

---

## Coordination Methods (for Router / Aggregator)

These methods are used by the coordination layer (Layer 3) to interact with the node. Some require the `X-Coordination-Key` header when `security.coordination_key` is configured.

### opend_capabilities

Returns the node's full capability profile and current load. Used by the router for node selection.

**Request:**
```json
{
  "jsonrpc": "2.0",
  "id": 1,
  "method": "opend_capabilities",
  "params": {}
}
```

**Response:**
```json
{
  "jsonrpc": "2.0",
  "id": 1,
  "result": {
    "node_id": "0xa1b2c3...",
    "name": "my-opend-node",
    "version": "0.1.0",
    "allowed_providers": ["openai", "anthropic"],
    "max_policy": {
      "max_llm_calls": 20,
      "max_tool_calls": 50,
      "timeout_secs": 300
    },
    "capacity": {
      "max_workers": 4,
      "current_queue_depth": 2,
      "max_queue_depth": 100
    }
  }
}
```

### opend_getReceipts

Fetch receipts from the node. Used by the batch aggregator (status `"unanchored"`) to collect receipts for L1 anchoring, and by the scoring service (status `"recent"`) for reputation evaluation.

Requires `X-Coordination-Key` header (if configured).

**Request:**
```json
{
  "jsonrpc": "2.0",
  "id": 1,
  "method": "opend_getReceipts",
  "params": {
    "status": "unanchored",
    "limit": 100
  }
}
```

| Field | Type | Required | Description |
|-------|------|----------|-------------|
| `status` | string | no | `"unanchored"` (default) or `"recent"` (all receipts, newest first) |
| `limit` | number | no | Max receipts to return (default: 100) |

**Response:**
```json
{
  "jsonrpc": "2.0",
  "id": 1,
  "result": {
    "receipts": [{ "receipt": {}, "receipt_hash": "...", "node_sig": "..." }],
    "count": 1
  }
}
```

### opend_markAnchored

Mark receipts as anchored after the aggregator has submitted them to L1.

Requires `X-Coordination-Key` header (if configured).

**Request:**
```json
{
  "jsonrpc": "2.0",
  "id": 1,
  "method": "opend_markAnchored",
  "params": {
    "task_ids": ["0x0001...", "0x0002..."],
    "batch_id": 42,
    "tx_hash": "0xabc..."
  }
}
```

**Response:**
```json
{
  "jsonrpc": "2.0",
  "id": 1,
  "result": {
    "anchored": 2,
    "batch_id": 42
  }
}
```

### opend_getMemory

Retrieve encrypted agent memory.

**Request:**
```json
{
  "jsonrpc": "2.0",
  "id": 1,
  "method": "opend_getMemory",
  "params": {
    "agent_id": "my-agent",
    "version": 3
  }
}
```

| Field | Type | Required | Description |
|-------|------|----------|-------------|
| `agent_id` | string | yes | Agent identifier |
| `version` | number | no | Specific version (latest if omitted) |

### opend_putMemory

Store encrypted agent memory.

**Request:**
```json
{
  "jsonrpc": "2.0",
  "id": 1,
  "method": "opend_putMemory",
  "params": {
    "agent_id": "my-agent",
    "version": 4,
    "encrypted_blob": "base64-encoded-data...",
    "owner_pubkey": "hex-encoded-pubkey",
    "owner_signature": "hex-encoded-signature"
  }
}
```

### opend_announceMemory

Announce memory availability for P2P gossip replication. The receiving node validates the announcement (version check + owner signature verification using the provided `owner_pubkey`), then fetches the actual blob from the source peer.

Requires `X-Coordination-Key` header (if configured).

**Request:**
```json
{
  "jsonrpc": "2.0",
  "id": 1,
  "method": "opend_announceMemory",
  "params": {
    "agent_id": "my-agent",
    "version": 4,
    "blob_hash": "abcdef...",
    "owner_signature": "hex-encoded-65-byte-sig",
    "owner_pubkey": "hex-encoded-33-byte-compressed-pubkey",
    "source_node_id": "0xa1b2c3...",
    "timestamp": 1709000000
  }
}
```

| Field | Type | Required | Description |
|-------|------|----------|-------------|
| `agent_id` | string | yes | Agent identifier |
| `version` | number | yes | Memory version (must be > local version) |
| `blob_hash` | string | yes | SHA-256 hash of the encrypted blob (hex) |
| `owner_signature` | string | yes | Owner's secp256k1 signature over `(agent_id, version, blob_hash)` |
| `owner_pubkey` | string | yes | Owner's compressed public key (33 bytes, hex). Used for signature verification even for new/unknown agents. |
| `source_node_id` | string | yes | Node ID of the announcing peer |
| `timestamp` | number | yes | Announcement timestamp (ms since epoch) |

### opend_memoryDigest

Returns a map of `{agent_id: latest_version}` for all agents stored locally. Used by the anti-entropy protocol to discover version differences between peers.

Requires `X-Coordination-Key` header (if configured).

**Request:**
```json
{
  "jsonrpc": "2.0",
  "id": 1,
  "method": "opend_memoryDigest",
  "params": {}
}
```

**Response:**
```json
{
  "jsonrpc": "2.0",
  "id": 1,
  "result": {
    "versions": {
      "agent-a": 5,
      "agent-b": 3
    }
  }
}
```

---

## Admin Methods

### opend_halt

Stop accepting new tasks. In-flight tasks continue to completion.

**Request:**
```json
{
  "jsonrpc": "2.0",
  "id": 1,
  "method": "opend_halt",
  "params": {}
}
```

**Response:**
```json
{
  "jsonrpc": "2.0",
  "id": 1,
  "result": { "halted": true }
}
```

### opend_resume

Resume accepting tasks after a halt.

**Request:**
```json
{
  "jsonrpc": "2.0",
  "id": 1,
  "method": "opend_resume",
  "params": {}
}
```

**Response:**
```json
{
  "jsonrpc": "2.0",
  "id": 1,
  "result": { "resumed": true }
}
```

### opend_freezeAgent

Freeze a specific agent -- tasks for this agent will be rejected.

**Request:**
```json
{
  "jsonrpc": "2.0",
  "id": 1,
  "method": "opend_freezeAgent",
  "params": { "agent": "problematic-agent" }
}
```

**Response:**
```json
{
  "jsonrpc": "2.0",
  "id": 1,
  "result": { "frozen": true, "agent": "problematic-agent" }
}
```

---

## Error Codes

| Code | Meaning |
|------|---------|
| `-32700` | Parse error (invalid JSON) |
| `-32601` | Method not found |
| `-32602` | Invalid params |
| `-32000` | Execution failed |
| `-32001` | Resource not found |
| `-32003` | Provider not allowed by this node |
| `-32004` | Node is halted |
| `-32005` | Agent is frozen |

## Rate Limiting

The node applies per-IP rate limiting via `tower_governor`. When the limit is exceeded, the server returns HTTP 429 Too Many Requests.

Default limits (configurable in `node.json`):
- **Requests per second**: 10
- **Burst**: 20
