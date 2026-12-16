#!/usr/bin/env bash
# Runs the official RealWorld API spec collection against a running server.
# Uses newman when available; otherwise skips loudly (exit 0) because the
# repository's own integration tests (cargo test) cover the same endpoints.
# Usage: scripts/api-spec-test.sh [BASE_URL]   (default: http://127.0.0.1:8000)
set -uo pipefail

BASE_URL="${1:-http://127.0.0.1:8000}"
COLLECTION="${REALWORLD_COLLECTION:-}"

if ! command -v newman >/dev/null 2>&1; then
  echo "SKIP: newman is not installed; the built-in integration tests"
  echo "      (cargo test) already exercise the same endpoints."
  echo "      Install newman (npm i -g newman) and set REALWORLD_COLLECTION"
  echo "      to the path of conform/conduit.postman_collection.json to run"
  echo "      the official spec collection."
  exit 0
fi

if [ -z "$COLLECTION" ]; then
  echo "ERROR: set REALWORLD_COLLECTION=/path/to/conduit.postman_collection.json" >&2
  exit 2
fi

if [ ! -f "$COLLECTION" ]; then
  echo "ERROR: collection not found: $COLLECTION" >&2
  exit 2
fi

newman run "$COLLECTION" --env-var "baseUrl=$BASE_URL" --reporters cli