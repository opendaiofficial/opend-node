# opend Node Architecture

## Position in the Ecosystem

opend-node is **Layer 2 (Execution)** in the dAI ecosystem. It is an open execution engine that receives tasks, runs AI agent workflows, and produces cryptographically signed receipts. See [layer-model.md](layer-model.md) for the full ecosystem overview.

## Execution Model

opend-node operates as an **open execution engine**. Unlike traditional agent platforms where agents are pre-registered on the server:

- **dApps send full agent definitions** (tools, policy, system prompt, temperature) with each request
- **The node operator configures only** a resource ceiling: `allowed_providers` (which LLM backends to accept) and `max_policy` (maximum resource limits)
- **No agent pre-registration** is needed -- the `agents` config map is deprecated

This design means any dApp can use any node, as long as the node supports the required LLM provider and the request's resource needs fit within the node's ceiling.

## Crate Responsibilities

```
opend-cli          Binary entry point, config loading, startup banner, graceful shutdown
  |
opend-rpc          HTTP server, JSON-RPC, SSE streaming (/rpc/stream), metrics, middleware
  |
opend-core         Node logic: pipeline, proof, security, identity, store, scheduler, gossip, skill, pool (tools)
  |
opend-engine       AI runtime: agent loop, provider/tool traits, execution hooks
```

### opend-engine -- AI Runtime Core

Adapted from ZeroClaw's runtime philosophy. Contains:

- **Agent Loop** (`agent/execution.rs`): ReAct-style LLM -> tool -> LLM cycle. Iterates until the LLM produces a final response or limits are reached. Supports configurable `system_prompt` and `temperature` per request.
- **Provider Trait** (`providers/traits.rs`): Abstraction over LLM backends. Implementations include `AnthropicProvider`, `GeminiProvider`, and `OpenAiCompatibleProvider` (used for OpenAI, Mistral, DeepSeek, Groq, Cohere, Ollama). The factory in `bridge/factory.rs` dispatches by `provider_type`.
- **Tool Trait** (`tools/traits.rs`): Interface for external tools. Tools are provided by dApps in each request or via built-in/node-configured tools.
- **ExecutionHooks** (`hooks/traits.rs`): Decorator pattern allowing opend-core to inject tracing, cost tracking, and resource limits without modifying engine internals.

### opend-core -- Node Logic

- **Pipeline** (`pipeline/`): Stage pipeline (Validate → Connect → Execute → Prove → Persist) with rollback on failure. Inspired by reth's modular stage design.
  - **ValidateStage**: Resolves agent definition from request inline fields (primary), config fallback, or defaults. Validates `provider_type` against `allowed_providers`. Applies policy ceiling (`min(request, node.max_policy)` for each numeric field).
  - **ConnectStage**: Creates `CredentialGuard` for secure API key handling, builds the LLM provider via factory, **resolves tools** (MCP/HTTP/WASM/built-in/browser) with auth and caching, applies `DomainFilter` for SSRF protection, wraps tools with `McpSecurityGate` and `SecretScrubber`.
  - **ExecuteStage**: **Injects skills** into the system prompt (available_skills XML + activated full instructions). Runs the agent loop with a `CancellationToken` derived from the task's timeout deadline.
  - **ProveStage**: Finalizes execution trace, builds Merkle root, computes cost attestation, creates and signs the receipt.
  - **PersistStage**: Stores the signed receipt and traces locally.
- **Proof System** (`proof/`): Canonical hashing (sorted-key JSON + keccak256), Merkle trees for trace verification, execution tracer, cost attestor, receipt builder.
- **Security** (`security/`):
  - `CredentialGuard`: Wraps API keys in `Zeroizing<String>` for automatic memory wiping on drop.
  - `McpSecurityGate`: Validates tool responses for size limits and prompt injection patterns. Wired into every `TracedTool`.
  - `SecretScrubber`: Detects credential leaks in tool arguments before execution. Wired into every `TracedTool`.
  - `DomainFilter`: Enforces domain allowlist/blocklist for outbound tool calls. Blocks private/internal IP ranges (127.x, 10.x, 172.16.x, 192.168.x, 169.254.x, localhost, ::1) to prevent SSRF.
  - `ResourceLimits`: Atomic budget counters for max LLM calls and tool calls per task.
  - `TaskIsolation`: Per-task context with deadline tracking and output size limits.
- **Identity** (`identity.rs`): secp256k1 keypair management, node ID derivation (keccak256 of pubkey, last 20 bytes), receipt signing.
- **Scheduler** (`scheduler.rs`): Concurrency management via semaphore, circuit breakers per LLM provider, halt/freeze controls. Returns 429 when at capacity. No internal queue -- immediate execution or rejection.
- **Store** (`store/`): `ReceiptStore` trait with Memory and SQLite implementations. `MemoryStore` trait for encrypted agent memory (SQLite-backed).
- **Gossip** (`gossip.rs`): P2P memory gossip service. Discovers peers via the router's `/nodes` endpoint. Announces memory writes to peers (including `owner_pubkey` for verification). Handles incoming announcements with version check and cryptographic owner signature verification via the `owner_pubkey` field. After accepting an announcement, fetches the actual encrypted blob from the source peer via `opend_getMemory`, verifies blob hash integrity, and stores locally. Anti-entropy loop runs every 60 seconds: refreshes the peer list, picks a random peer, exchanges memory digests via `opend_memoryDigest`, and pulls any newer versions.
- **Bridge** (`bridge/`): `TracedTool` and `TracedProvider` decorators that integrate security (McpSecurityGate, SecretScrubber) and observability (tracing, cost attestation, resource limits). Provider factory (`factory.rs`) dispatches by `provider_type` to `AnthropicProvider`, `GeminiProvider`, or `OpenAiCompatibleProvider` (OpenAI, Mistral, DeepSeek, Groq, Cohere, Ollama). HTTP connection pooling and timeouts.

### Provider Layer

The node supports multiple LLM providers through dedicated implementations:

- **AnthropicProvider**: Native Claude API (messages format).
- **GeminiProvider**: Native Google Gemini API.
- **OpenAiCompatibleProvider**: OpenAI-compatible REST API. Used for OpenAI, Mistral, DeepSeek, Groq, Cohere, and Ollama (each with appropriate default base URLs).

The factory in `bridge/factory.rs` dispatches by `provider_type` from the request. Supported values: `anthropic`, `gemini`, `openai`, `mistral`, `deepseek`, `groq`, `cohere`, `ollama`. Unknown types fall back to OpenAI-compatible.

### Tool Ecosystem

Tools are resolved at **ConnectStage** via `ToolPool` (`pool.rs`). Four tool types are supported:

- **MCP** (`ToolConfig::Mcp`): Connects to Model Context Protocol servers. Supports auth (Bearer, Header, Basic) and TTL-based caching (5 min default) for tool list fetches.
- **WASM** (`ToolConfig::Wasm`): Extism sandbox for secure plugin execution. Configurable `allowed_hosts`, `allowed_paths`, and `max_memory_mb` (default 64). Plugins expose `describe` and `execute` functions.
- **Built-in** (`ToolConfig::BuiltIn`): Node-native tools: `opend_kv_store` (key-value store), `opend_utils` (json_parse, base64_encode, base64_decode, time_now, hash_sha256), `opend_sleep` (bounded delay).
- **Browser** (config-driven): Remote WebSocket CDP for browser automation. Compatible with Steel.dev, Browserless.io, or any CDP endpoint. Exposed as `opend_browser` when configured.

### Skill Support (Anthropic Agent Skills standard)

Skills extend agent capabilities via the SKILL.md format. Implemented in `skill/`:

- **Parser** (`parser.rs`): YAML frontmatter (`---` ... `---`) + Markdown body. Validates name, description, allowed_tools.
- **3-tier progressive loading**: Discovery (metadata only) → Activation (full instructions loaded) → Execution (injected into system prompt).
- **Filesystem discovery**: `SkillIndex` scans configured directories; subdirs with `SKILL.md` are skills. First directory wins on name conflict.
- **4 ways to load** (`SkillRef`): `inline` (skill_md string), `url` (with optional Bearer/Header/Basic auth, TTL cache), `registry` (search API + fetch), `named` (node-local from SkillIndex).
- **Prompt injection**: `build_available_skills_xml` injects metadata for all available skills; `build_activated_skills_instructions` injects full instructions for activated skills. Both are appended to the system prompt at **ExecuteStage**.

### opend-rpc -- HTTP Server

Axum-based JSON-RPC server:

- **Server** (`server.rs`): Route configuration with Tower middleware (TraceLayer, TimeoutLayer, CorsLayer, GovernorLayer for rate limiting). Routes: `POST /rpc`, `POST /rpc/stream`, `GET /health`, `GET /info`, `GET /metrics`, `GET /subscribe`.
- **Methods** (`methods.rs`): RPC handlers for execution, status queries, receipt retrieval, capabilities reporting, coordination layer APIs (receipts, anchoring, memory), and admin controls (halt, resume, freeze).
- **Streaming** (`/rpc/stream`): SSE endpoint for token-by-token LLM response streaming. Same request format as `opend_execute`; returns Server-Sent Events with incremental tokens.
- **Metrics** (`metrics.rs`): Prometheus metrics (request counts, durations, queue depth).
- **State** (`state.rs`): Shared application state including identity, scheduler, receipt store, memory store, gossip service, skill index, and event bus.

### opend-cli -- Binary Entry Point

CLI with `run`, `doctor`, `info`, `help`, and `--version` commands. Handles configuration loading from `OPEND_CONFIG` env var (or `node.json`), state initialization, startup banner, router registration, heartbeat loop, gossip startup, and graceful shutdown (SIGTERM/Ctrl+C).

## Data Flow

```
1. Request arrives via POST /rpc or POST /rpc/stream (from dApp or router)
   Contains: agent name, intent, inputs, LLM provider spec, tools, policy, system prompt, skills

2. RPC Handler
   Check halt/freeze status, parse JSON-RPC, check idempotency, create PipelineContext
   Resolve skills (inline/url/registry/named) → ctx.activated_skills
   Load node skill metadata → ctx.node_skill_metadata

3. Pipeline Execution
   ValidateStage    Resolve inline agent definition, validate provider, apply policy ceiling
   ConnectStage     Create CredentialGuard, build Provider via factory, resolve tools (MCP/HTTP/WASM/built-in)
   ExecuteStage     Inject skills into system prompt, run agent loop (LLM -> parse -> tool -> repeat) with cancellation token
   ProveStage       Finalize trace, build Merkle root, create signed receipt
   PersistStage     Store receipt + traces locally

4. Response
   /rpc:       Return task_id, result, receipt_hash to caller
   /rpc/stream: SSE stream with token-by-token LLM output
```

## Router Scheduling (Layer 3)

opend-router integrates scheduling into the `opend_execute` RPC method. Adding a `schedule` field to execute params creates a recurring schedule instead of running immediately. The node has no scheduling awareness and receives standard `opend_execute` requests.

- **Store**: SQLite-backed `ScheduleStore` with CRUD (create, list, delete) per API key.
- **API**: All via `POST /rpc` -- `opend_execute` with `schedule` field creates a schedule; `opend_listSchedules` lists schedules; `opend_deleteSchedule` removes one.
- **Overlap policies**: `skip` (do not run if previous still running), `allow` (run concurrently), `cancel` (skip if already running).
- **Evaluator**: Tick loop evaluates cron expressions, dispatches `opend_execute` to nodes via the router's internal forwarding function. Exhausted schedules (max_executions reached) are disabled automatically.

## What the Node Does NOT Do

These concerns belong to other layers in the ecosystem:

| Concern | Layer | Handled By |
|---------|-------|------------|
| Task routing / load balancing | Layer 3 | opend-router |
| Cron scheduling / recurring tasks | Layer 3 | opend-router scheduler |
| Fee market pricing | Layer 3 | opend-router / on-chain |
| Node registration / staking | Layer 3 / L1 | Router + on-chain registry |
| Batch anchoring to L1 | Layer 1 | Batch aggregator service |
| Receipt exploration | Layer 0 | opend-scan |
| Agent/tool definition | Layer 4 | dApps (sent inline with each request) |

The node exposes coordination APIs (`opend_capabilities`, `opend_getReceipts`, `opend_markAnchored`, memory methods) so that these external services can interact with it. The `opend_getReceipts` method supports `status: "unanchored"` (for the Aggregator) and `status: "recent"` (for the Scoring service). See [coordination-interface.md](coordination-interface.md).

## Design Patterns

| Pattern | Where | Purpose |
|---------|-------|---------|
| Stage Pipeline | `pipeline/` | Modular execution with rollback, inspired by reth |
| Decorator | `bridge/` (TracedTool/TracedProvider) | Add security + observability without modifying engine |
| Builder | `proof/receipt.rs` (ReceiptBuilder) | Fluent receipt construction |
| Factory | `bridge/factory.rs` (create_provider_from_spec) | Create providers from runtime config |
| Progressive Loading | `skill/` (SkillIndex, SkillResolver) | 3-tier skill discovery (metadata → activation → execution) |
| Repository | `store/` (ReceiptStore, MemoryStore traits) | Abstract persistence behind traits |
| Strategy | `providers/traits.rs` (Provider trait) | Swap LLM providers at runtime |
| Circuit Breaker | `scheduler.rs` | Protect against cascading LLM failures |
| Zeroize | `security/credential_guard.rs` | Secure memory cleanup for API keys |
| Tower Middleware | `server.rs` | Cross-cutting concerns (rate limit, timeout, CORS) |

## Security Model

1. **Zero Key Storage**: API keys exist only in `CredentialGuard` (backed by `Zeroizing<String>`) during execution, wiped on drop.
2. **Resource Limits**: Atomic counters enforce max LLM calls and tool calls per task. Task-level timeout via `CancellationToken`.
3. **MCP Security Gate**: Validates tool responses for size limits and prompt injection patterns. Active on every tool call.
4. **Secret Scrubber**: Detects credential leaks in tool arguments before they are sent.
5. **SSRF Protection**: `DomainFilter` blocks outbound tool calls to private/internal IP ranges and enforces domain allowlist/blocklist.
6. **Rate Limiting**: Per-IP rate limiting via `tower_governor` at the HTTP layer.
7. **Policy Ceiling**: The node's `max_policy` caps all request policies, preventing resource abuse.
8. **Task Isolation**: Each task gets its own context, resource boundaries, and deadline.

## Decentralization Model

Each opend node is an independent execution endpoint:

- **Identity**: secp256k1 keypair persisted in a key file. Node ID derived from public key (keccak256, last 20 bytes). Used for receipt signing and signed registration with the router.
- **Proof**: Every execution produces a signed receipt that can be independently verified.
- **Consensus-less**: Nodes do not coordinate with each other for execution. They execute independently and produce proofs.
- **Discovery**: Nodes register with the router using signed requests (`keccak256(url || node_id || timestamp)` signed with the node's secp256k1 key). The router verifies that the registering node controls the claimed `node_id`. Heartbeats use the same signature scheme to prevent spoofing.
- **Memory Gossip**: When a memory store is configured and a router is connected, nodes replicate encrypted agent memory via P2P gossip. Announcements carry `owner_pubkey` for cryptographic verification of all agents (including new ones). Nodes fetch blobs after accepting announcements and verify hash integrity. Anti-entropy digest exchange ensures eventual consistency even if push announcements are missed.
- **Solo mode**: A node can operate without any coordination layer, accepting direct RPC calls from dApps.
