#!/usr/bin/env bash
# Rebuilds the sample contract history from fixtures/versions. Usage: scripts/versions.sh [output file]
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OUT="${1:-$ROOT/site/public/samples/northkiln/.well-known/agent-contract.json}"
rm -f "$OUT"
WORK="$(mktemp -d)"; trap 'rm -rf "$WORK"' EXIT
for page in "$ROOT"/fixtures/versions/*.html; do
  cp "$page" "$WORK/index.html"
  cargo run -q -p aether-cli -- contract "$WORK" --contract-version "$(basename "$page" .html)" --history "$OUT"
done
