# opend-node -- Decentralized AI Execution Engine

**opend** (decentralized execution) is a verifiable AI execution node -- the **Layer 2 (Execution)** of the dAI ecosystem. It runs AI agent workflows and produces cryptographically signed receipts that prove what was executed, how much it cost, and who ran it.

## What is opend-node?

opend-node is infrastructure for AI automation, similar to a blockchain validator but for AI execution. dApps define their agents (tools, skills, workflows) and submit execution requests. The node:

1. **Receives** task requests via JSON-RPC
2. **Executes** AI agent workflows using the dApp's provided LLM API key
3. **Produces** cryptographically signed execution receipts with full trace data
4. **Reports** capabilities and load to the coordination layer

```
dApp ──RPC──> opend Node ──> Signed Receipt
                 |                |
                 v                v
           AI Execution     Verifiable Proof
          (LLM + Tools)    (Trace + Cost + Sig)
```

## Layer Model

opend-node is one layer in a larger ecosystem. Each layer has its own repository:

```
Layer 4: Applications      dApps (your code)
Layer 3: Coordination      opend-router (task routing, fee market, discovery)
Layer 2: Execution         opend-node (THIS REPO)
Layer 1: Settlement        opend-contracts (L1 anchoring, staking)
Layer 0: Data              opend-scan (receipt explorer)
```

The node operates independently and can be used directly (solo mode) or as part of a coordinated network. See [docs/layer-model.md](docs/layer-model.md) for the full ecosystem design.

## Installation

### One-line install (Linux / macOS)

```bash
curl -sSfL https://raw.githubusercontent.com/opend/opend/main/node/scripts/install.sh | bash
```

This auto-detects your OS and architecture and installs the `opend` binary to `~/.opend/bin`.

### Download pre-built binary

Pre-built binaries for every release are available on the [Releases](https://github.com/opend/opend/releases) page:

| Platform | Architecture | Binary |
|----------|-------------|--------|
| Linux | x86_64 | `opend-vX.Y.Z-x86_64-unknown-linux-gnu.tar.gz` |
| Linux | ARM64 | `opend-vX.Y.Z-aarch64-unknown-linux-gnu.tar.gz` |
| macOS | Intel | `opend-vX.Y.Z-x86_64-apple-darwin.tar.gz` |
| macOS | Apple Silicon | `opend-vX.Y.Z-aarch64-apple-darwin.tar.gz` |
| Windows | x86_64 | `opend-vX.Y.Z-x86_64-pc-windows-msvc.zip` |

```bash
# Example: Linux x86_64
curl -LO https://github.com/opend/opend/releases/latest/download/opend-latest-x86_64-unknown-linux-gnu.tar.gz
tar xzf opend-*.tar.gz
sudo mv opend-*/opend /usr/local/bin/
opend info
```

### Docker (recommended for servers)

```bash
docker compose -f docker/compose.yml up -d
curl http://localhost:4269/health
```

### Build from source

```bash
# Requires Rust 1.82+
cargo build --release
./target/release/opend info
```

### Quick setup

```bash
./scripts/setup.sh    # Creates data dir, config, builds binary
./scripts/run.sh      # Start with proper config
```

## Quick Start

### First run

```bash
# If installed via script or binary:
opend run

# If built from source:
OPEND_CONFIG=node.json ./target/release/opend run
```

### First Request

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
      }
    }
  }'
```

## Configuration

Create a `node.json` file:

```json
{
  "node": {
    "key_file": "./data/node.key",
    "max_workers": 4
  },
  "rpc": {
    "host": "0.0.0.0",
    "port": 4269
  },
  "agents": {
    "my-agent": {
      "tools": [],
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

## Key Design Decisions

- **Zero Key Storage**: LLM API keys are passed per-request and securely wiped from memory using `zeroize` after execution. The node never stores credentials.
- **Verifiable Execution**: Every task produces a signed `ExecutionReceipt` with a Merkle root of the execution trace, enabling independent verification.
- **dApp-Provided Tools**: Tools and skills are external -- defined by dApps. The node provides the integration layer (MCP, HTTP, WASM).
- **Stage Pipeline**: Execution flows through Validate -> Connect -> Execute -> Prove -> Persist stages, each with rollback capability.
- **Layer Separation**: The node is a pure execution engine. Routing, pricing, and anchoring are handled by separate services.

## RPC API

### Execution Methods (for dApps)

| Method | Description |
|--------|-------------|
| `opend_execute` | Execute a task and return a signed receipt |
| `opend_status` | Check task execution status |
| `opend_receipt` | Retrieve a signed execution receipt |
| `opend_nodeInfo` | Get node identity and capabilities |
| `opend_costPolicy` | Get agent cost policy (resource limits) |

### Coordination Methods (for router / aggregator)

| Method | Description |
|--------|-------------|
| `opend_capabilities` | Full node capability and load report |
| `opend_getReceipts` | Export receipts for batch anchoring |
| `opend_markAnchored` | Mark receipts as anchored after L1 submission |

### Utility Endpoints

| Endpoint | Description |
|----------|-------------|
| `GET /health` | Node health with load metrics |
| `GET /info` | Node identity and agent list |
| `GET /metrics` | Prometheus metrics |

See [docs/rpc-api.md](docs/rpc-api.md) for full API documentation.

## Documentation

- [Layer Model](docs/layer-model.md) -- Full ecosystem layer design and comparisons
- [Architecture](docs/architecture.md) -- Node internals, crate responsibilities, patterns
- [Coordination Interface](docs/coordination-interface.md) -- API contract for router/aggregator
- [Receipt Format](docs/receipt-format.md) -- Receipt v0 specification, hashing, verification
- [RPC API](docs/rpc-api.md) -- All RPC methods with schemas
- [Cost Attestation](docs/cost-attestation.md) -- Token tracking and cost recording
- [Deployment](docs/deployment.md) -- Docker, configuration, monitoring
- [dApp Integration](docs/dapp-integration.md) -- How dApps integrate with opend

## Related Repositories

| Repo | Layer | Description | Status |
|------|-------|-------------|--------|
| `opend` (this) | L2 Execution | Node binary | Active |
| `opend-router` | L3 Coordination | Task routing and fee market | Planned |
| `opend-contracts` | L1 Settlement | BatchAnchor, NodeRegistry, staking | Planned |
| `opend-scan` | L0 Data | Receipt explorer | Planned |

## Development

```bash
cargo test                        # Run all tests
cargo check                       # Check compilation
RUST_LOG=debug cargo run -- run   # Run with debug logging
```

### Scripts

| Script | Purpose |
|--------|---------|
| `scripts/setup.sh` | First-time setup (config, data dir, build) |
| `scripts/run.sh` | Start node with config |
| `scripts/dev-check.sh` | Full dev cycle: fmt, clippy, test, build |
| `scripts/doctor.sh` | Environment diagnostics |
| `scripts/healthcheck.sh` | Probe a running node |
| `scripts/test-execute.sh` | Send a real execution request |
| `scripts/benchmark.sh` | Measure endpoint latency |
| `scripts/backup.sh` | Backup node data |
| `scripts/cross-build.sh` | Build for all platforms |
| `scripts/install.sh` | One-line installer for end-users |

### Cross-compilation

```bash
# Build for all platforms (requires cross: cargo install cross)
./scripts/cross-build.sh v0.1.0

# Or build for a specific target
cargo build --release --target aarch64-unknown-linux-gnu
```

## License

MIT
