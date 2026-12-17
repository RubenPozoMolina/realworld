#!/usr/bin/env bash
# run-tests.sh - run the complete automated test suite for Conduit (RealWorld).
#
# The suite has five layers:
#   1. cargo test          - unit + integration (API spec, security, perf)
#   2. node --test         - frontend logic + headless-browser end-to-end
#   3. audit-css.sh        - every class used by markup has a stylesheet rule
#   4. smoke-test.sh       - live acceptance run against a running stack
#   5. contrast-scan.mjs   - WCAG AA contrast verification (light + dark)
#
# Layers 2 and 4 need a running server. If REALWORLD_BASE is not set the
# script starts the release binary itself on a random free port, with a
# freshly generated secret, seeds demo data and tears it down at the end.
#
# Usage: ./run-tests.sh [quick]
set -euo pipefail

cd "$(dirname "$0")"
ROOT="$PWD"
QUICK="${1:-full}"

GREEN='\033[0;32m'; RED='\033[0;31m'; BOLD='\033[1m'; NC='\033[0m'
PASS_COUNT=0; FAIL_COUNT=0

step() { # step <name> <command...>
  local name="$1"; shift
  echo ""
  echo "${BOLD}==> ${name}${NC}"
  if "$@"; then
    echo "${GREEN}--- PASS: ${name}${NC}"
    PASS_COUNT=$((PASS_COUNT + 1))
  else
    echo "${RED}--- FAIL: ${name}${NC}"
    FAIL_COUNT=$((FAIL_COUNT + 1))
  fi
}

cleanup() {
  if [[ -n "${OWN_SERVER_PID:-}" ]] && kill -0 "$OWN_SERVER_PID" 2>/dev/null; then
    kill "$OWN_SERVER_PID" 2>/dev/null || true
    wait "$OWN_SERVER_PID" 2>/dev/null || true
  fi
  [[ -n "${OWN_DB:-}" ]] && rm -f "$OWN_DB" "$OWN_DB-shm" "$OWN_DB-wal"
}
trap cleanup EXIT

# --- Start our own server when no external one is targeted -------------------
if [[ -z "${REALWORLD_BASE:-}" ]]; then
  if [[ ! -x target/release/realworld ]]; then
    echo "Building release binary..."
    cargo build --release
  fi
  PORT=$(node -e 'const s=require("net").createServer();s.listen(0,"127.0.0.1",()=>{console.log(s.address().port);s.close()})')
  OWN_DB="$(mktemp -u /tmp/conduit-tests.XXXXXX.db)"
  export JWT_SECRET="$(head -c 48 /dev/urandom | od -An -tx1 | tr -d ' \n')"
  export DATABASE_PATH="$OWN_DB"
  export LISTEN_ADDR="127.0.0.1:$PORT"
  export REALWORLD_SEED=true
  export RUST_LOG=warn
  target/release/realworld &
  OWN_SERVER_PID=$!
  echo "Started test server on port $PORT (pid $OWN_SERVER_PID, db $OWN_DB)"
  export REALWORLD_BASE="http://127.0.0.1:$PORT"
fi

echo "Test target: $REALWORLD_BASE"

# --- Layer 1: Rust unit + integration tests --------------------------------
step "cargo test (unit, api_spec, security, perf)" cargo test

# --- Layer 2a: frontend logic tests (no server needed) -----------------------
step "frontend logic tests (markdown, router, validation, api-client)" \
  node --test frontend-tests/markdown.test.mjs frontend-tests/router.test.mjs \
             frontend-tests/validation.test.mjs frontend-tests/api-client.test.mjs

# --- Layer 2b: headless-browser end-to-end behaviour -------------------------
if [[ "$QUICK" != "quick" ]]; then
  step "browser e2e suite (real Chrome: every button, form, dialog)" \
    node --test frontend-tests/e2e-behaviour.test.mjs
fi

# --- Layer 3: CSS class coverage audit --------------------------------------
step "CSS class audit" ./scripts/audit-css.sh

# --- Layer 4: live smoke test ------------------------------------------------
step "smoke test (live server: API + browser controls)" ./scripts/smoke-test.sh "$REALWORLD_BASE"

# --- Layer 5: WCAG AA contrast scan ------------------------------------------
if [[ "$QUICK" != "quick" ]]; then
  step "WCAG AA contrast scan (light + dark, 8 page states)" \
    node frontend-tests/contrast-scan.mjs "$REALWORLD_BASE"
fi

echo ""
echo "=============================================="
echo " ${BOLD}Layers passed: ${PASS_COUNT}, failed: ${FAIL_COUNT}${NC}"
if (( FAIL_COUNT > 0 )); then
  exit 1
fi
echo " ALL TEST LAYERS PASSED"