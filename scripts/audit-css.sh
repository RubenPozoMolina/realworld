#!/usr/bin/env bash
# Audits that every CSS class used by the frontend (JS + HTML) has at least
# one rule in web/css/index.css. Exits non-zero on any gap.
set -euo pipefail
cd "$(dirname "$0")/.."
export LC_ALL=C

CSS=web/css/index.css
used="$(
  {
    grep -rhoE 'className = "[^"]+"' web/js web/index.html
    grep -rhoE "className = '[^']+'" web/js web/index.html
    grep -rhoE 'class="[^"]+"' web/js web/index.html
  } | sed -E "s/^(className = |class=)[\"']//; s/[\"']$//" | tr ' ' '\n' | sort -u
)"

missing=0
for class in $used; do
  if ! grep -qE "\.${class}([^.[:alnum:]_-]|$)" "$CSS"; then
    echo "MISSING CSS RULE: .$class"
    missing=1
  fi
done
if [ "$missing" -eq 0 ]; then
  echo "OK: every class used by the frontend has a CSS rule."
fi
exit "$missing"