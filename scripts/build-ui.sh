#!/usr/bin/env bash
# Builds app/index.html, the one page every program shows, from the Rust interface in ui-rs/.
#   bash scripts/build-ui.sh
# Needs rustup. Downloads Trunk (pinned, checksum checked) when it is not installed.
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/.." && pwd)
VERSION=0.22.3
rustup target add wasm32-unknown-unknown
if ! command -v trunk >/dev/null 2>&1; then
  case "$(uname -s)-$(uname -m)" in
    Linux-x86_64) T=x86_64-unknown-linux-gnu; SUM=755255661b7742c87dcf7f966d71c5b0b36cc45ab937305f3a5d297c46f5e797 ;;
    Darwin-arm64) T=aarch64-apple-darwin; SUM=776623d7dc86ee370eac8314d5ff1a09a63386cedd19005f768be20df34330b6 ;;
    Darwin-x86_64) T=x86_64-apple-darwin; SUM=0865976d89c349a3ee7bb87f4f4310dd86f7f86c106f513ba30718b5346e2576 ;;
    *) echo "install trunk $VERSION first (cargo install trunk --version $VERSION --locked)"; exit 1 ;;
  esac
  DIR=$(mktemp -d)
  curl -fsSL "https://github.com/trunk-rs/trunk/releases/download/v$VERSION/trunk-$T.tar.gz" -o "$DIR/trunk.tar.gz"
  echo "$SUM  $DIR/trunk.tar.gz" | if command -v sha256sum >/dev/null; then sha256sum -c -; else shasum -a 256 -c -; fi
  tar -xzf "$DIR/trunk.tar.gz" -C "$DIR"
  export PATH="$DIR:$PATH"
fi
cd "$ROOT/ui-rs"
trunk build --release --locked
cargo run --release --locked --bin bundle
