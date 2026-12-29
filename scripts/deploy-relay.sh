#!/usr/bin/env bash
# Deploy the relay between browser and phone. It is one worker with one Durable Object class.
#
# Usage:  scripts/deploy-relay.sh
# Env:    CLOUDFLARE_API_TOKEN   (Account > Workers Scripts > Edit)
#         CLOUDFLARE_ACCOUNT_ID
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
NAME=aether-relay
TAG=v1
HELPER="$ROOT/scripts/cf-assets.mjs"
log() { printf '\033[1;36m▸\033[0m %s\n' "$*"; }
die() { printf '\033[1;31m✖\033[0m %s\n' "$*" >&2; exit 1; }
: "${CLOUDFLARE_API_TOKEN:?CLOUDFLARE_API_TOKEN is not set}"
: "${CLOUDFLARE_ACCOUNT_ID:?CLOUDFLARE_ACCOUNT_ID is not set}"
ACC="https://api.cloudflare.com/client/v4/accounts/$CLOUDFLARE_ACCOUNT_ID/workers"
AUTH=(-H "Authorization: Bearer $CLOUDFLARE_API_TOKEN")
WORK="$(mktemp -d)"; trap 'rm -rf "$WORK"' EXIT

# cf <out-file> <expected-codes-regex> <curl args...>
cf() {
  local code
  code="$(curl -sS --retry 3 --retry-delay 2 -o "$1" -w '%{http_code}' "${AUTH[@]}" "${@:3}")" || die "network error"
  [[ "$code" =~ ^($2)$ ]] || { node "$HELPER" check "$1" "HTTP $code" >&2 || true; die "unexpected HTTP $code"; }
}

cf "$WORK/list.json" 200 "$ACC/scripts"
node - "$WORK" "$NAME" "$TAG" <<'JS'
const { readFileSync, writeFileSync } = require("node:fs");
const [work, name, tag] = process.argv.slice(2);
const known = JSON.parse(readFileSync(`${work}/list.json`, "utf8")).result.find((s) => s.id === name);
const metadata = {
  main_module: "index.js",
  compatibility_date: "2026-11-01",
  bindings: [{ type: "durable_object_namespace", name: "BOX", class_name: "Box" }],
};
// The class is created once. Later uploads must not repeat the migration.
if (known?.migration_tag !== tag) metadata.migrations = { new_tag: tag, steps: [{ new_sqlite_classes: ["Box"] }] };
writeFileSync(`${work}/metadata.json`, JSON.stringify(metadata));
JS
log "deploying worker '$NAME'"
cf "$WORK/script.json" "200|201" -X PUT -F "metadata=@$WORK/metadata.json;type=application/json" \
  -F "index.js=@$ROOT/relay/index.js;filename=index.js;type=application/javascript+module" "$ACC/scripts/$NAME"
node "$HELPER" check "$WORK/script.json" "script deploy"
cf "$WORK/sub.json" "200|201" -H "Content-Type: application/json" -X POST \
  --data '{"enabled":true,"previews_enabled":false}' "$ACC/scripts/$NAME/subdomain"
cf "$WORK/acct.json" 200 "$ACC/subdomain"
URL="https://$NAME.$(node "$HELPER" get "$WORK/acct.json" result.subdomain).workers.dev"
for _ in $(seq 1 20); do
  if [[ "$(curl -fsS "$URL/healthz" 2>/dev/null)" == ok ]]; then log "live: $URL"; exit 0; fi
  sleep 3
done
die "the relay did not come up at $URL"
