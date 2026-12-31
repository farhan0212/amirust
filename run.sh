#!/usr/bin/env bash
# Jalankan AmiRust (server Rust + frontend hasil build) di http://127.0.0.1:8787
set -euo pipefail
cd "$(dirname "$0")"
export PATH="$HOME/.cargo/bin:$PATH"

if [ ! -d apps/web/dist ]; then
  echo "→ build frontend…"
  (cd apps/web && npm install --no-audit --no-fund && npm run build)
fi

if [ "${AMIRUST_RELEASE:-1}" = "1" ]; then
  cargo build -p ab-server --release
  BIN=./target/release/amirust-server
else
  cargo build -p ab-server
  BIN=./target/debug/amirust-server
fi

exec "$BIN" --port "${AMIRUST_PORT:-8787}" --data "${AMIRUST_DATA:-data}" --web apps/web/dist