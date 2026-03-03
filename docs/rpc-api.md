# opend RPC API Reference

## Transport

- **Protocol**: HTTP POST
- **Endpoint**: `/rpc`
- **Content-Type**: `application/json`
- **Format**: JSON-RPC 2.0

All RPC methods are sent as JSON-RPC 2.0 requests to the `/rpc` endpoint.

## Utility Endpoints

### GET /health

Health check endpoint with load metrics. Used by the coordination layer for routing decisions.

**Response:**
```json
{
  "status": "ok",
  "version": "0.1.0",
  "load": {
    "queue_depth": 2,
    "max_workers": 4
  }
}
```

### GET /info

Node identity and agent list with load metrics.

**Response:**
```json
{
  "node_id": "a1b2c3d4...",
  "version": "0.1.0",
  "agents": ["agent-1", "agent-2"],
  "load": {
    "queue_depth": 2,
    "max_workers": 4
  }
}
```

### GET /metrics

Prometheus metrics endpoint. Returns metrics in Prometheus text format.

---

## Execution Methods (for dApps)

### opend_execute

Execute a task using a configured agent.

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
    "idempotency_key": "unique-request-id-123"
  }
}
```

**Parameters:**

| Field | Type | Required | Description |
|-------|------|----------|-------------|
| `agent` | string | yes | Name of the agent profile to use |
| `intent` | string | yes | Natural language description of the task |
| `inputs` | object | yes | Structured inputs for the task |
| `provider.provider_type` | string | yes | LLM provider (e.g., "openai") |
| `provider.model` | string | yes | Model name (e.g., "gpt-4o") |
| `provider.api_key` | string | yes | API key (wiped from memory after use) |
| `provider.base_url` | string | no | Custom API endpoint URL |
| `idempotency_key` | string | no | Deduplication key for retries |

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
  "params": {
    "task_id": "a1b2c3..."
  }
}
```

**Response:**
```json
{
  "jsonrpc": "2.0",
  "id": 1,
  "result": {
    "status": "completed"
  }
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
  "params": {
    "task_id": "a1b2c3..."
  }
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
    "node_id": "a1b2c3...",
    "version": "0.1.0",
    "agents": ["my-agent"],
    "queue_depth": 0
  }
}
```

### opend_costPolicy

Get the resource limits and cost policy for a given agent. This reports what limits the node enforces; actual market pricing is determined by the coordination layer.

**Request:**
```json
{
  "jsonrpc": "2.0",
  "id": 1,
  "method": "opend_costPolicy",
  "params": {
    "agent": "my-agent"
  }
}
```

**Response:**
```json
{
  "jsonrpc": "2.0",
  "id": 1,
  "result": {
    "agent": "my-agent",
    "policy": {
      "max_llm_calls": 10,
      "max_tool_calls": 20,
      "timeout_secs": 120
    },
    "allowed_providers": ["openai"],
    "tool_types": ["mcp", "http"]
  }
}
```

---

## Coordination Methods (for Router / Aggregator)

These methods are designed for the coordination layer (Layer 3) to interact with the node. See [coordination-interface.md](coordination-interface.md) for full interaction patterns.

### opend_capabilities

Returns the node's full capability profile and current load.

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
    "node_id": "0xabcdef...",
    "version": "0.1.0",
    "agents": {
      "my-agent": {
        "allowed_providers": ["openai", "anthropic"],
        "tool_types": ["mcp", "http"],
        "policy": {
          "max_llm_calls": 10,
          "max_tool_calls": 20,
          "timeout_secs": 120
        }
      }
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

Fetch receipts from the node. Used by the batch aggregator to collect receipts for L1 anchoring.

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

**Parameters:**

| Field | Type | Required | Description |
|-------|------|----------|-------------|
| `status` | string | no | `"unanchored"` (default) |
| `limit` | number | no | Max receipts to return (default: 100) |

**Response:**
```json
{
  "jsonrpc": "2.0",
  "id": 1,
  "result": {
    "receipts": [ { "receipt": {}, "receipt_hash": "...", "node_sig": "..." } ],
    "count": 1
  }
}
```

### opend_markAnchored

Mark receipts as anchored after the aggregator has submitted them to L1.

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

---

## Error Codes

| Code | Meaning |
|------|---------|
| `-32700` | Parse error (invalid JSON) |
| `-32601` | Method not found |
| `-32602` | Invalid params |
| `-32000` | Execution failed |
| `-32001` | Resource not found |

## Rate Limiting

The node applies per-IP rate limiting via `tower_governor`. When the limit is exceeded, the server returns HTTP 429 Too Many Requests.

Default limits (configurable in `node.json`):
- **Requests per second**: 10
- **Burst**: 20
