# syntax=docker/dockerfile:1
# Basalt node — multi-stage build
# Usage:
#   docker run -d --name basalt -p 9944:9944 -p 30333:30333 \
#     -v basalt-data:/data ghcr.io/basalt-l1/basalt-node:latest \
#     --validator --base-path /data ...
FROM rust:1.93-bookworm AS builder

RUN apt-get update && apt-get install -y --no-install-recommends \
      clang libclang-dev protobuf-compiler pkg-config libssl-dev cmake \
      build-essential git make file \
    && rm -rf /var/lib/apt/lists/* \
    && rustup target add wasm32v1-none

# Debian bookworm 装的是 clang-14，libclang.so 在 llvm-14 目录，不在 ldconfig 默认路径
ENV LIBCLANG_PATH=/usr/lib/llvm-14/lib

WORKDIR /src
COPY . .

RUN cargo build --release --locked -p basalt-node

FROM debian:bookworm-slim

RUN apt-get update && apt-get install -y --no-install-recommends \
      ca-certificates libssl3 \
    && rm -rf /var/lib/apt/lists/* \
    && useradd -m -u 1000 -s /usr/sbin/nologin basalt

COPY --from=builder /src/target/release/basalt-node /usr/local/bin/basalt-node

USER basalt
WORKDIR /home/basalt
VOLUME ["/data"]
EXPOSE 30333 9944 9615

ENTRYPOINT ["basalt-node"]
CMD ["--chain", "mainnet", "--base-path", "/data", \
     "--rpc-port", "9944", "--rpc-cors", "all", "--rpc-external", \
     "--listen-addr", "/ip4/0.0.0.0/tcp/30333", "--no-telemetry"]
