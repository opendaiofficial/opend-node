.PHONY: build dev test fmt clippy check docker clean setup run cross-build

build:
	cargo build --release

dev:
	cargo build

test:
	cargo test --workspace

fmt:
	cargo fmt --all

fmt-check:
	cargo fmt --all -- --check

clippy:
	cargo clippy --workspace --all-targets -- -D warnings

check:
	cargo check --workspace

docker:
	docker build -f docker/Dockerfile -t opend-node .

setup:
	./scripts/setup.sh

run:
	./scripts/run.sh

cross-build:
	./scripts/cross-build.sh $(VERSION)

clean:
	cargo clean
	rm -rf dist/

all: fmt-check clippy test build
