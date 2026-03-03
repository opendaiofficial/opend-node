# opend Node Architecture

## Position in the Ecosystem

opend-node is **Layer 2 (Execution)** in the dAI ecosystem. It is a pure execution engine that receives tasks, runs AI agent workflows, and produces cryptographically signed receipts. See [layer-model.md](layer-model.md) for the full ecosystem overview.

## Crate Responsibilities

```
opend-cli          Binary entry point, config loading, graceful shutdown
  |
opend-rpc          HTTP server, JSON-RPC, metrics, middleware
  |
opend-core         Node logic: pipeline, proof, security, identity, store, scheduler
  |
opend-engine       AI runtime: agent loop, provider/tool traits, execution hooks
```

### opend-engine -- AI Runtime Core

Adapted from ZeroClaw's runtime philosophy. Contains:

- **Agent Loop** (`agent/execution.rs`): ReAct-style LLM -> tool -> LLM cycle. Iterates until the LLM produces a final response or max iterations is reached.
- **Provider Trait** (`providers/traits.rs`): Abstraction over LLM backends. Any OpenAI-compatible API works.
- **Tool Trait** (`tools/traits.rs`): Interface for external tools. Tools are provided by dApps, not built into the node.
- **ExecutionHooks** (`hooks/traits.rs`): Decorator pattern allowing opend-core to inject tracing, cost tracking, and resource limits without modifying engine internals.

### opend-core -- Node Logic

- **Pipeline** (`pipeline/`): Stage pipeline (Validate -> Connect -> Execute -> Prove -> Persist) with rollback on failure. Inspired by reth's modular stage design.
- **Proof System** (`proof/`): Canonical hashing (sorted-key JSON + keccak256), Merkle trees for trace verification, execution tracer, cost attestor, receipt builder.
- **Security** (`security/`): CredentialGuard (zeroize API keys), McpSecurityGate (injection detection), ResourceLimits (atomic budget counters), TaskIsolation (per-task sandboxing).
- **Identity** (`identity.rs`): secp256k1 keypair management, node ID derivation, receipt signing.
- **Scheduler** (`scheduler.rs`): Local task queue with priority ordering, per-agent concurrency limits, and circuit breakers per LLM provider. This manages THIS node's resources only; cross-node routing is a Layer 3 concern.
- **Store** (`store/`): ReceiptStore trait with Memory and SQLite implementations, file-based TraceStore.
- **Bridge** (`bridge.rs`): TracedTool/TracedProvider decorators for observability. OpenAI-compatible provider factory.

### opend-rpc -- HTTP Server

Axum-based JSON-RPC server:

- **Server** (`server.rs`): Route configuration with Tower middleware (TraceLayer, TimeoutLayer, CorsLayer, GovernorLayer for rate limiting).
- **Methods** (`methods.rs`): RPC handlers for execution, status queries, receipt retrieval, capabilities reporting, and coordination layer APIs.
- **Metrics** (`metrics.rs`): Prometheus metrics (request counts, durations, queue depth).
- **State** (`state.rs`): Shared application state.

### opend-cli -- Binary Entry Point

CLI with `run`, `doctor`, and `info` commands. Handles configuration loading, state initialization, and graceful shutdown (SIGTERM/Ctrl+C).

## Data Flow

```
1. Request arrives via POST /rpc (from dApp or router)
   Contains: agent name, intent, inputs, LLM provider spec (with API key)

2. RPC Handler
   Parse JSON-RPC, check idempotency, create PipelineContext

3. Pipeline Execution
   ValidateStage    Lookup agent, verify provider allowlist, generate TaskId
   ConnectStage     Create CredentialGuard, build Provider, init tracer + limits
   ExecuteStage     Run agent loop (LLM -> parse -> tool -> repeat)
   ProveStage       Finalize trace, build Merkle root, create signed receipt
   PersistStage     Store receipt + traces locally

4. Response
   Return task_id, result, receipt_hash to caller
```

## What the Node Does NOT Do

These concerns belong to other layers in the ecosystem:

| Concern | Layer | Handled By |
|---------|-------|------------|
| Task routing / load balancing | Layer 3 | opend-router |
| Fee market pricing | Layer 3 | opend-router / on-chain |
| Node registration / staking | Layer 3 / L1 | On-chain registry |
| Batch anchoring to L1 | Layer 1 | Batch aggregator service |
| Receipt exploration | Layer 0 | opend-scan |
| Agent/tool definition | Layer 4 | dApps |

The node exposes coordination APIs (`opend_capabilities`, `opend_getReceipts`, `opend_markAnchored`) so that these external services can interact with it. See [coordination-interface.md](coordination-interface.md).

## Design Patterns

| Pattern | Where | Purpose |
|---------|-------|---------|
| Stage Pipeline | `pipeline/` | Modular execution with rollback, inspired by reth |
| Decorator | `bridge.rs` (TracedTool/TracedProvider) | Add observability without modifying engine |
| Builder | `proof/receipt.rs` (ReceiptBuilder) | Fluent receipt construction |
| Factory | `bridge.rs` (create_provider_from_spec) | Create providers from runtime config |
| Repository | `store/` (ReceiptStore trait) | Abstract persistence behind trait |
| Strategy | `providers/traits.rs` (Provider trait) | Swap LLM providers at runtime |
| Circuit Breaker | `scheduler.rs` | Protect against cascading LLM failures |
| Zeroize | `security/credential_guard.rs` | Secure memory cleanup for API keys |
| Tower Middleware | `server.rs` | Cross-cutting concerns (rate limit, timeout, CORS) |

## Security Model

1. **Zero Key Storage**: API keys exist only in `CredentialGuard` during execution, wiped via `zeroize` on drop.
2. **Resource Limits**: Atomic counters enforce max LLM calls and tool calls per task.
3. **MCP Security Gate**: Validates tool responses for size limits and prompt injection patterns.
4. **Rate Limiting**: Per-IP rate limiting via `tower_governor` at the HTTP layer.
5. **Policy Enforcement**: Per-agent policies define allowed providers, call budgets, and timeouts.
6. **Task Isolation**: Each task gets its own context and resource boundaries.

## Decentralization Model

Each opend node is an independent execution endpoint:

- **Identity**: secp256k1 keypair persisted in a key file. Node ID derived from public key.
- **Proof**: Every execution produces a signed receipt that can be independently verified.
- **Consensus-less**: Nodes do not coordinate with each other. They execute independently and produce proofs.
- **Discovery**: Nodes report capabilities via `opend_capabilities`. The coordination layer (Layer 3) maintains the network view.
- **Solo mode**: A node can operate without any coordination layer, accepting direct RPC calls from dApps.
