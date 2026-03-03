# Contributing to opend

Thank you for considering contributing to opend. This document covers the basics
of building, testing, and submitting changes.

## Prerequisites

- Rust 1.82+ (stable)
- Docker (optional, for container builds)

## Building

```bash
cargo build            # debug build
cargo build --release  # optimized build
```

Or use the Makefile shortcuts:

```bash
make build     # release build
make dev       # debug build
```

## Running Tests

```bash
make test      # run all tests
cargo test -p opend-engine   # single crate
cargo test -p opend-core
cargo test -p opend-rpc
```

## Code Quality

Before submitting a PR, ensure these all pass:

```bash
make fmt       # auto-format
make clippy    # lints
make test      # tests
```

CI runs the same checks on every push and pull request.

## Project Structure

```
crates/
  opend-engine/   AI runtime: agent loop, Provider/Tool traits, hooks
  opend-core/     Node logic: config, pipeline, proof, security, store
  opend-rpc/      HTTP server, JSON-RPC handlers, metrics, middleware
  opend-cli/      Binary entry point, config loading, graceful shutdown
```

- `opend-engine` is the lowest-level crate with no internal dependencies.
- `opend-core` depends on `opend-engine`.
- `opend-rpc` depends on `opend-core` and `opend-engine`.
- `opend-cli` depends on all three.

## Pull Requests

1. Fork the repository and create a branch from `main`.
2. Make your changes with clear, focused commits.
3. Ensure `make fmt`, `make clippy`, and `make test` pass.
4. Open a pull request with a description of what changed and why.

## Code Style

- Follow standard Rust conventions (`rustfmt` defaults).
- Avoid comments that just narrate what code does. Comments should explain *why*.
- Public APIs should have `///` doc comments.
- Errors should use the project's error types (`NodeError`, `thiserror`, `anyhow`).

## License

By contributing, you agree that your contributions will be licensed under the
MIT License.
