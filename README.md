# opend-node -- Decentralized AI Execution Engine

**opend** is a verifiable AI execution node -- the **Layer 2 (Execution)** of the dAI ecosystem. It runs AI agent workflows and produces cryptographically signed receipts that prove what was executed, how much it cost, and who ran it.

## What is opend-node?

opend-node is infrastructure for AI automation, similar to a blockchain validator but for AI execution. It operates as an **open execution engine**: dApps send full agent definitions (tools, policy, system prompt) with each request. The node:

1. **Receives** task requests via JSON-RPC
2. **Validates** the request against the node's resource ceiling (allowed providers, max policy)
3. **Executes** AI agent workflows using the dApp's provided LLM API key
4. **Produces** cryptographically signed execution receipts with full trace data
5. **Reports** capabilities and load to the coordination layer

```
dApp ──RPC──> opend Node ──> Signed Receipt
                 |                |
                 v                v
           AI Execution     Verifiable Proof
          (LLM + Tools)    (Trace + Cost + Sig)
```

The node can run in **standalone mode** (direct dApp connections) or join a **network** (behind an opend-router for load balancing and discovery).

## Installation

### Build from source

```bash
# Requires Rust 1.82+
cargo build --release
./target/release/opend info
```

### Docker (recommended for servers)

```bash
docker compose -f docker/compose.yml up -d
curl http://localhost:4269/health
```

### Quick setup

```bash
./scripts/setup.sh    # Creates data dir, config, builds binary
./scripts/run.sh      # Start with proper config
```

## Quick Start

### Start the node

```bash
# Default config from ./node.json (or OPEND_CONFIG env var)
opend run

# Built from source
OPEND_CONFIG=data/node.json ./target/release/opend run
```

On startup you'll see:

```
  opend v0.1.0
  Node ID   : 0xa1b2c3d4...
  RPC       : http://0.0.0.0:4269
  Workers   : 4
  Providers : openai, anthropic
  Router    : (standalone mode)
  Receipts  : ./data/receipts.db
  Memory    : ./data/memory.db
```

### Send your first request

dApps send the full agent definition inline with each request -- no pre-registration needed:

```bash
curl -X POST http://localhost:4269/rpc \
  -H "Content-Type: application/json" \
  -d '{
    "jsonrpc": "2.0",
    "id": 1,
    "method": "opend_execute",
    "params": {
      "agent": "my-agent",
      "intent": "Summarize this document",
      "inputs": {"url": "https://example.com/doc"},
      "provider": {
        "provider_type": "openai",
        "model": "gpt-4o",
        "api_key": "sk-your-key-here"
      },
      "tools": [
        {"type": "http", "endpoint": "https://api.example.com/fetch", "name": "fetch_doc"}
      ],
      "policy": {
        "max_llm_calls": 10,
        "max_tool_calls": 20,
        "timeout_secs": 120
      },
      "system_prompt": "You are a document summarizer."
    }
  }'
```

Response:

```json
{
  "jsonrpc": "2.0",
  "id": 1,
  "result": {
    "task_id": "a1b2c3...",
    "result": { "text": "The document discusses...", "iterations": 3 },
    "receipt_hash": "deadbeef..."
  }
}
```

### Check node health

```bash
curl http://localhost:4269/health
```

```json
{
  "status": "ok",
  "version": "0.1.0",
  "name": "my-opend-node",
  "load": { "queue_depth": 0, "max_workers": 4 }
}
```

## Configuration

Create a `node.json` file (or set `OPEND_CONFIG` to your config path):

```json
{
  "node": {
    "key_file": "./data/node.key",
    "max_workers": 4,
    "name": "my-opend-node",
    "router_url": null,
    "public_url": null,
    "allowed_providers": ["openai", "anthropic"],
    "max_policy": {
      "max_tool_calls": 50,
      "max_llm_calls": 20,
      "timeout_secs": 300
    }
  },
  "rpc": {
    "host": "0.0.0.0",
    "port": 4269,
    "rate_limit": {
      "requests_per_second": 10,
      "burst": 20
    }
  },
  "agents": {},
  "scheduler": {
    "max_queue_depth": 100,
    "circuit_breaker": {
      "failure_threshold": 5,
      "recovery_timeout_secs": 30
    }
  },
  "security": {
    "mcp_gate": {
      "max_response_size_bytes": 1048576,
      "max_response_time_secs": 30,
      "detect_injection": true
    },
    "coordination_key": null
  },
  "storage": {
    "receipts_db": "./data/receipts.db",
    "memory_db": "./data/memory.db"
  },
  "skills": {
    "enabled": true,
    "dirs": ["./skills"],
    "registry_url": null,
    "cache_ttl_secs": 3600,
    "entries": {}
  }
}
```

### Key fields

| Field | Description |
|-------|-------------|
| `node.key_file` | Path to secp256k1 private key (auto-generated on first run) |
| `node.max_workers` | Maximum concurrent task executions |
| `node.name` | Human-readable node name (shown in `/health` and router) |
| `node.router_url` | Router URL to join a network (null = standalone mode) |
| `node.public_url` | Externally-reachable URL for router registration (optional) |
| `node.allowed_providers` | LLM providers this node accepts (empty = any) |
| `node.max_policy` | Resource ceiling -- caps any request's policy values |
| `agents` | Deprecated. Leave as `{}`. dApps send agent definitions inline. |
| `security.coordination_key` | Shared key for coordination layer APIs (optional) |
| `storage.receipts_db` | SQLite path for receipt storage |
| `storage.memory_db` | SQLite path for encrypted agent memory |
| `skills.enabled` | Enable skill support (default: true) |
| `skills.dirs` | Directories to scan for SKILL.md files |
| `skills.registry_url` | Default skill registry URL (optional) |
| `skills.cache_ttl_secs` | TTL for fetched skill cache (default: 3600) |

## Network Mode

To join a network of nodes behind an opend-router:

1. Set `router_url` in your config to the router's address
2. Optionally set `public_url` to your externally-reachable address (important if `rpc.host` is `0.0.0.0`)
3. Start the node -- it will automatically register with the router and send heartbeats every 30 seconds

```json
{
  "node": {
    "router_url": "http://router.example.com:8080",
    "public_url": "http://my-node.example.com:4269"
  }
}
```

When connected to a router:
- The node registers on startup via `POST /nodes/register`
- A heartbeat task runs every 30s to keep the node alive in the router's registry
- The router polls the node's `/health` and `opend_capabilities` for routing decisions
- If a memory store is configured, P2P memory gossip syncs encrypted agent memory across nodes

## Logging

Structured logging via `tracing`:

```bash
# Default: human-readable, info level
opend run

# Debug logging
RUST_LOG=debug opend run

# JSON format (for log aggregation)
OPEND_LOG_FORMAT=json opend run

# Fine-grained control
RUST_LOG=opend_core=debug,opend_rpc=info opend run
```

| Variable | Values | Default |
|----------|--------|---------|
| `RUST_LOG` | `error`, `warn`, `info`, `debug`, `trace` | `info` |
| `OPEND_LOG_FORMAT` | `pretty`, `json` | `pretty` |

## Key Design Decisions

- **Open Execution Engine**: The node does not pre-configure agents. dApps send full agent definitions (tools, policy, system prompt, temperature) with each request. The node operator only sets a resource ceiling (`allowed_providers`, `max_policy`).
- **Zero Key Storage**: LLM API keys are passed per-request and securely wiped from memory using `zeroize` after execution. The node never stores credentials.
- **Verifiable Execution**: Every task produces a signed `ExecutionReceipt` with a Merkle root of the execution trace, enabling independent verification.
- **Stage Pipeline**: Execution flows through Validate -> Connect -> Execute -> Prove -> Persist stages, each with rollback capability.
- **Layer Separation**: The node is a pure execution engine. Routing, pricing, and anchoring are handled by separate services.

## RPC API

### Execution Methods (for dApps)

| Method | Description |
|--------|-------------|
| `opend_execute` | Execute a task with inline agent definition, return signed receipt |
| `opend_status` | Check task execution status |
| `opend_receipt` | Retrieve a signed execution receipt |
| `opend_nodeInfo` | Get node identity, allowed providers, and policy ceiling |
| `opend_costPolicy` | Get node-level resource limits |
| `opend_cancelTask` | Cancel a running task |
| `opend_listSkills` | List skills installed on the node |

### Coordination Methods (for router / aggregator)

| Method | Description |
|--------|-------------|
| `opend_capabilities` | Node capability and load report |
| `opend_getReceipts` | Export receipts for batch anchoring |
| `opend_markAnchored` | Mark receipts as anchored after L1 submission |
| `opend_getMemory` | Retrieve encrypted agent memory |
| `opend_putMemory` | Store encrypted agent memory |
| `opend_announceMemory` | Announce memory availability (P2P gossip) |
| `opend_memoryDigest` | Get digest of all local memory versions |

### Admin Methods

| Method | Description |
|--------|-------------|
| `opend_halt` | Stop accepting new tasks |
| `opend_resume` | Resume accepting tasks |
| `opend_freezeAgent` | Freeze a specific agent |

### Utility Endpoints

| Endpoint | Description |
|----------|-------------|
| `GET /health` | Node health with load metrics |
| `GET /info` | Node identity, providers, policy ceiling |
| `GET /metrics` | Prometheus metrics |
| `GET /subscribe` | Server-Sent Events stream of execution events |
| `POST /rpc/stream` | SSE streaming of LLM responses (same request format as `opend_execute`) |

See [docs/rpc-api.md](docs/rpc-api.md) for full API documentation.

## CLI Commands

```bash
opend run       # Start the execution node (default)
opend doctor    # Run diagnostic checks
opend info      # Print version and description
opend --help    # Show help
opend --version # Print version
```

## Documentation

- [Architecture](docs/architecture.md) -- Node internals, crate responsibilities, patterns
- [Receipt Format](docs/receipt-format.md) -- Receipt v0 specification, hashing, verification
- [RPC API](docs/rpc-api.md) -- All RPC methods with schemas
- [Cost Attestation](docs/cost-attestation.md) -- Token tracking and cost recording
- [Deployment](docs/deployment.md) -- Docker, configuration, monitoring
- [dApp Integration](docs/dapp-integration.md) -- How dApps integrate with opend

## Development

```bash
cargo test                        # Run all tests
cargo check                       # Check compilation
cargo clippy --all-targets        # Lint
RUST_LOG=debug cargo run -- run   # Run with debug logging
```

### Scripts

| Script | Purpose |
|--------|---------|
| `scripts/setup.sh` | First-time setup (config, data dir, build) |
| `scripts/run.sh` | Start node with config |
| `scripts/dev-check.sh` | Full dev cycle: fmt, clippy, test, build |
| `scripts/healthcheck.sh` | Probe a running node |
| `scripts/test-execute.sh` | Send a real execution request |
| `scripts/cross-build.sh` | Build for all platforms |
| `scripts/install.sh` | One-line installer for end-users |

## License

MIT
