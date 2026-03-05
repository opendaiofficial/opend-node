# Deployment Guide

This guide covers deploying the **opend node** (Layer 2: Execution). The node can run in standalone mode (direct dApp connections) or as part of a coordinated network (behind an opend-router).

## Docker Deployment

### Build and Run

```bash
docker build -f docker/Dockerfile -t opend-node .

docker run -d \
  -p 4269:4269 \
  -v opend-data:/data \
  --name opend-node \
  opend-node

docker logs opend-node
```

### Docker Compose

```bash
docker compose -f docker/compose.yml up -d
```

The compose file:
- Maps port 4269
- Mounts a persistent volume at `/data` (for node key, receipts, and memory)
- Sets `RUST_LOG=info`
- Includes a health check

### Custom Configuration

Mount a config file:

```bash
docker run -d \
  -p 4269:4269 \
  -v $(pwd)/node.json:/data/node.json \
  -v opend-data:/data \
  opend-node
```

## Manual Deployment

### Build from Source

```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
cargo build --release
# Binary is at target/release/opend
```

### System Dependencies

- OpenSSL development libraries (`libssl-dev` on Debian/Ubuntu, `openssl-devel` on RHEL)
- pkg-config

### Run

```bash
mkdir -p ./data

# Default config
./target/release/opend run

# Custom config
OPEND_CONFIG=./node.json ./target/release/opend run

# Diagnostics
./target/release/opend doctor
```

## Configuration Reference

### Node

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
  }
}
```

| Field | Default | Description |
|-------|---------|-------------|
| `key_file` | (required) | Path to secp256k1 private key. Auto-generated on first run. |
| `max_workers` | `4` | Maximum concurrent task executions. |
| `name` | `null` | Human-readable node name. Shown in `/health`, `/info`, and router. |
| `router_url` | `null` | Router URL to join a network. `null` = standalone mode. |
| `public_url` | `null` | Externally-reachable URL for router registration. If omitted, built from `rpc.host:rpc.port`. Set this if `rpc.host` is `0.0.0.0`. |
| `allowed_providers` | `[]` | LLM providers this node accepts. Empty = accept any. |
| `max_policy` | see below | Resource ceiling that caps all request policies. |

### RPC

```json
{
  "rpc": {
    "host": "0.0.0.0",
    "port": 4269,
    "rate_limit": {
      "requests_per_second": 10,
      "burst": 20
    }
  }
}
```

| Field | Default | Description |
|-------|---------|-------------|
| `host` | `0.0.0.0` | Listen address. |
| `port` | `4269` | Listen port. |
| `rate_limit.requests_per_second` | `10` | Per-IP rate limit. |
| `rate_limit.burst` | `20` | Burst allowance. |

### Scheduler

```json
{
  "scheduler": {
    "max_queue_depth": 100,
    "circuit_breaker": {
      "failure_threshold": 5,
      "recovery_timeout_secs": 30
    }
  }
}
```

| Field | Default | Description |
|-------|---------|-------------|
| `max_queue_depth` | `100` | Maximum pending tasks before rejecting with 429. |
| `circuit_breaker.failure_threshold` | `5` | Consecutive failures before tripping the breaker. |
| `circuit_breaker.recovery_timeout_secs` | `30` | Seconds before retrying after the breaker trips. |

### Security

```json
{
  "security": {
    "mcp_gate": {
      "max_response_size_bytes": 1048576,
      "max_response_time_secs": 30,
      "detect_injection": true
    },
    "coordination_key": null
  }
}
```

| Field | Default | Description |
|-------|---------|-------------|
| `mcp_gate.max_response_size_bytes` | `1048576` (1 MB) | Max size of MCP tool responses. |
| `mcp_gate.max_response_time_secs` | `30` | Timeout for MCP tool responses. |
| `mcp_gate.detect_injection` | `true` | Enable prompt injection detection in tool outputs. |
| `coordination_key` | `null` | Shared secret for coordination layer APIs (`opend_markAnchored`, etc.). |

### Storage

```json
{
  "storage": {
    "receipts_db": "./data/receipts.db",
    "memory_db": "./data/memory.db"
  }
}
```

| Field | Default | Description |
|-------|---------|-------------|
| `receipts_db` | `./data/receipts.db` | SQLite path for receipt storage. Empty = in-memory. |
| `memory_db` | `./data/memory.db` | SQLite path for encrypted agent memory. Empty = disabled. |

### Deprecated Fields

| Field | Notes |
|-------|-------|
| `agents` | Leave as `{}`. dApps send agent definitions inline with each request. |

## Logging Configuration

opend uses structured logging via `tracing`. Two environment variables control log output:

| Variable | Values | Default | Description |
|----------|--------|---------|-------------|
| `RUST_LOG` | `error`, `warn`, `info`, `debug`, `trace` | `info` | Log level filter. Supports per-module filters. |
| `OPEND_LOG_FORMAT` | `pretty`, `json` | `pretty` | Output format. Use `json` for log aggregation systems. |

Examples:

```bash
# Production: info level, JSON for log aggregation
RUST_LOG=info OPEND_LOG_FORMAT=json ./opend run

# Development: debug level, human-readable
RUST_LOG=debug ./opend run

# Fine-grained: debug for core, info for RPC
RUST_LOG=opend_core=debug,opend_rpc=info ./opend run

# Trace everything (very verbose)
RUST_LOG=trace ./opend run
```

## Joining a Network

To join a network of opend nodes behind a router:

### 1. Configure the router URL

```json
{
  "node": {
    "router_url": "http://router.example.com:8080",
    "public_url": "http://my-node.example.com:4269"
  }
}
```

Set `public_url` to the address other nodes and the router can reach your node at. This is especially important when `rpc.host` is `0.0.0.0` (which listens on all interfaces but isn't a valid address for other machines to connect to).

### 2. Start the node

```bash
opend run
```

On startup, the node will:
1. **Signed registration**: Compute a timestamped signature (`keccak256(url || node_id || timestamp)`) using its secp256k1 key and send it with `POST {router_url}/nodes/register`
2. Start a heartbeat task that sends signed heartbeats via `POST {router_url}/nodes/heartbeat` every 30 seconds
3. If a memory store is configured, start P2P memory gossip with other nodes discovered via the router

When the router has `require_signature: true` (recommended for production), only nodes that can prove ownership of their claimed `node_id` via signature are accepted. The timestamp must be within 60 seconds of the router's clock.

### 3. Verify registration

```bash
# Check the router's node list
curl http://router.example.com:8080/nodes
```

Your node should appear with its `node_id`, `name`, and `allowed_providers`.

### What happens during operation

- The **router polls** your node's `/health` and `opend_capabilities` periodically to check health and update capabilities
- The **heartbeat** keeps your node in the router's registry (nodes that miss heartbeats for `ttl_secs` are removed)
- The **router forwards** `opend_execute` requests to your node based on provider support and load
- **Memory gossip** (if enabled) syncs encrypted agent memory across nodes for continuity

## Monitoring

### Prometheus Metrics

The `/metrics` endpoint exposes Prometheus metrics:

- `opend_rpc_requests_total` -- Total RPC requests by method
- `opend_rpc_request_duration_ms` -- Request duration histogram
- `opend_executions_total` -- Total executions by status
- `opend_scheduler_queue_depth` -- Current queue depth

### Grafana Dashboard

Point Grafana at the Prometheus scrape target `http://opend-node:4269/metrics`.

## Graceful Shutdown

The node handles SIGTERM and Ctrl+C gracefully:

1. Stops accepting new connections
2. Waits for in-flight requests to complete
3. Exits cleanly

## Health Checks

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

Use in Docker/Kubernetes health probes:

```yaml
healthcheck:
  test: ["CMD", "curl", "-f", "http://localhost:4269/health"]
  interval: 30s
  timeout: 5s
  retries: 3
```
