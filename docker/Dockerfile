FROM rust:1.82-bookworm AS builder

WORKDIR /build
COPY . .
RUN apt-get update -qq && apt-get install -y -qq pkg-config libssl-dev && \
    cargo build --release --bin opend

FROM debian:bookworm-slim

RUN apt-get update -qq && \
    apt-get install -y -qq --no-install-recommends ca-certificates curl && \
    rm -rf /var/lib/apt/lists/*

COPY --from=builder /build/target/release/opend /usr/local/bin/opend

RUN mkdir -p /data
WORKDIR /data

EXPOSE 4269

ENV RUST_LOG=info
ENV OPEND_LOG_FORMAT=json
ENV OPEND_CONFIG=/data/node.json

HEALTHCHECK --interval=30s --timeout=5s --retries=3 \
    CMD curl -f http://localhost:4269/health || exit 1

ENTRYPOINT ["opend"]
CMD ["run"]
