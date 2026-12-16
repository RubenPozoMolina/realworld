#!/usr/bin/env bash
# Micro-benchmark: measures list-endpoint latency against a running server.
# Usage: scripts/benchmark.sh [BASE_URL] [REQUESTS]   (defaults: 127.0.0.1:8000, 200)
# Requires curl; reports p50/p95/p99 and throughput.
set -euo pipefail

BASE_URL="${1:-http://127.0.0.1:8000}"
REQUESTS="${2:-200}"
TMP="$(mktemp)"
trap 'rm -f "$TMP"' EXIT

# Warm-up so the first requests do not pollute the numbers.
for _ in 1 2 3 4 5; do
  curl -s -o /dev/null "$BASE_URL/api/articles?limit=20" || true
done

start_ts=$(date +%s%N)
limited=0
for i in $(seq 1 "$REQUESTS"); do
  req_start=$(date +%s%N)
  code=$(curl -s -o /dev/null -w '%{http_code}' "$BASE_URL/api/articles?limit=20&offset=$((i % 5 * 20))")
  req_end=$(date +%s%N)
  if [ "$code" = "429" ]; then
    limited=$((limited + 1))
    continue
  fi
  echo $(( (req_end - req_start) / 1000000 )) >> "$TMP"
  if [ "$code" != "200" ]; then
    echo "unexpected status $code on request $i" >&2
    exit 1
  fi
done
end_ts=$(date +%s%N)

sort -n "$TMP" -o "$TMP"
count=$(wc -l < "$TMP")
if [ "$count" -eq 0 ]; then
  echo "benchmark: every request was rate limited (429); raise RATE_LIMIT_PER_MINUTE" >&2
  exit 1
fi
p50=$(sed -n "$(( count / 2 ))p" "$TMP")
p95=$(sed -n "$(( count * 95 / 100 ))p" "$TMP")
p99=$(sed -n "$(( count * 99 / 100 ))p" "$TMP")
total_ms=$(( (end_ts - start_ts) / 1000000 ))
[ "$total_ms" -gt 0 ] && rps=$(( REQUESTS * 1000 / total_ms )) || rps=0

echo "GET /api/articles?limit=20 — $REQUESTS sequential requests ($limited rate-limited)"
echo "  p50: ${p50} ms"
echo "  p95: ${p95} ms"
echo "  p99: ${p99} ms"
echo "  throughput: ~${rps} req/s (sequential curl, one connection at a time)"