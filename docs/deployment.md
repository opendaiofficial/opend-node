# Deployment Guide

> This guide covers deploying the **opend node** (Layer 2: Execution). The node can be run in solo mode (direct dApp connections) or as part of a coordinated network (behind a opend-router).

## Docker Deployment

### Build and Run

```bash
# Build the image
docker build -f docker/Dockerfile -t opend-node .

# Run with default config
docker run -d \
  -p 4269:4269 \
  -v opend-data:/data \
  --name opend-node \
  opend-node

# Check logs
docker logs opend-node
```

### Docker Compose

```bash
docker compose -f docker/compose.yml up -d
```

The compose file:
- Maps port 4269
- Mounts a persistent volume at `/data` (for node key and receipts)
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
# Install Rust (if needed)
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh

# Build release binary
cargo build --release

# Binary is at target/release/opend
```

### System Dependencies

- OpenSSL development libraries (`libssl-dev` on Debian/Ubuntu, `openssl-devel` on RHEL)
- pkg-config

### Run

```bash
# Create data directory
mkdir -p ./data

# Run with default config
./target/release/opend run

# Run with custom config
OPEND_CONFIG=./node.json ./target/release/opend run

# Run diagnostics
./target/release/opend doctor
```

## Configuration Reference

See `node.json.example` for a full example. Key sections:

### Node

```json
{
  "node": {
    "key_file": "./data/node.key",
    "max_workers": 4
  }
}
```

- `key_file`: Path to the node's secp256k1 private key. Auto-generated on first run.
- `max_workers`: Maximum concurrent task executions.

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

### Agents

```json
{
  "agents": {
    "my-agent": {
      "tools": [
        {"type": "mcp", "endpoint": "http://localhost:3000"},
        {"type": "http", "endpoint": "http://api.example.com", "name": "search"}
      ],
      "allowed_providers": ["openai"],
      "policy": {
        "max_tool_calls": 20,
        "max_llm_calls": 10,
        "timeout_secs": 120
      }
    }
  }
}
```

### Scheduler

```json
{
  "scheduler": {
    "max_queue_depth": 100,
    "per_agent_limit": 2,
    "circuit_breaker": {
      "failure_threshold": 5,
      "recovery_timeout_secs": 30
    }
  }
}
```

### Storage

```json
{
  "storage": {
    "traces_path": "./data/traces",
    "receipts_db": "./data/receipts.db"
  }
}
```

## Monitoring

### Prometheus Metrics

The `/metrics` endpoint exposes Prometheus metrics:

- `opend_rpc_requests_total` -- Total RPC requests by method
- `opend_rpc_request_duration_ms` -- Request duration histogram
- `opend_executions_total` -- Total executions by status
- `opend_scheduler_queue_depth` -- Current queue depth

### Grafana Dashboard

Point Grafana at the Prometheus scrape target `http://opend-node:4269/metrics`.

### Logging

Structured JSON logging is enabled by default. Control log level with `RUST_LOG`:

```bash
RUST_LOG=info    # Production
RUST_LOG=debug   # Development
RUST_LOG=trace   # Debugging
```

## Graceful Shutdown

The node handles SIGTERM and Ctrl+C gracefully:

1. Stops accepting new requests
2. Waits for in-flight requests to complete
3. Exits cleanly

## Health Checks

```bash
curl http://localhost:4269/health
# {"status":"ok","version":"0.1.0","load":{"queue_depth":0,"max_workers":4}}
```

Use in Docker/Kubernetes health probes:

```yaml
healthcheck:
  test: ["CMD", "curl", "-f", "http://localhost:4269/health"]
  interval: 30s
  timeout: 5s
  retries: 3
```
