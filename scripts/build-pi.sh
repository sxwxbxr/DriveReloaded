#!/usr/bin/env bash
# Baut Server und MCP für den Pi (aarch64, Debian 12) lokal in Docker, ohne GitHub-Actions.
# Aufruf vom Repo-Wurzelordner: scripts/build-pi.sh [zielordner]   (Standard: target/pi)
# Danach: scripts/deploy-pi.sh target/pi
set -euo pipefail
OUT=${1:-target/pi}
# bookworm wie der Pi: gleiche glibc. Ein Volume hält Registry und Build-Cache zwischen den Läufen.
MSYS_NO_PATHCONV=1 docker run --rm \
  -v "$(pwd)":/src -w /src \
  -v dr-pi-cargo:/usr/local/cargo/registry -v dr-pi-target:/target \
  -e CARGO_TARGET_DIR=/target \
  -e CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=aarch64-linux-gnu-gcc \
  -e CC_aarch64_unknown_linux_gnu=aarch64-linux-gnu-gcc \
  rust:1-bookworm sh -c '
    set -e
    apt-get update -qq && apt-get install -y -qq gcc-aarch64-linux-gnu >/dev/null
    rustup target add aarch64-unknown-linux-gnu
    cargo build --release --locked -p drivereloaded-server -p drivereloaded-mcp --target aarch64-unknown-linux-gnu
    mkdir -p /src/'"$OUT"'
    cp /target/aarch64-unknown-linux-gnu/release/drivereloaded-server /target/aarch64-unknown-linux-gnu/release/drivereloaded-mcp /src/'"$OUT"'/'
ls -l "$OUT"
