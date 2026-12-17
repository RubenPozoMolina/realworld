#!/usr/bin/env bash
# Audits that every CSS class used by the frontend (JS + HTML) has at least
# one rule in web/css/index.css. Covers every syntax the code uses to assign
# classes: class="..." attributes, class: "..." in h() attribute objects,
# and className = "..." / className = `...` (template literals).
# Exits non-zero on any gap.
set -euo pipefail
cd "$(dirname "$0")/.."
export LC_ALL=C

CSS=web/css/index.css

# Extract the quoted value of every class assignment and split into tokens.
# Template literals may contain ${...} conditionals; those fragments are
# filtered out below (tokens must be pure [A-Za-z0-9_-]).
values="$(
  {
    grep -rhoE 'class="[^"]+"' web/js web/index.html
    grep -rhoE 'class: "[^"]+"' web/js
    grep -rhoE 'className = "[^"]+"' web/js web/index.html
    grep -rhoE 'className = `[^`]+`' web/js
  } | sed -E 's/^[^"]*"//; s/"$//; s/^[^`]`//; s/`$//'
)"

missing=0
checked=0
while IFS= read -r token; do
  [ -n "$token" ] || continue
  checked=$((checked + 1))
  if ! grep -qE "\.${token}([^.[:alnum:]_-]|$)" "$CSS"; then
    echo "MISSING CSS RULE: .$token"
    missing=1
  fi
done < <(printf '%s\n' "$values" | tr ' ' '\n' | grep -E '^[A-Za-z][A-Za-z0-9_-]*$' | sort -u)

if [ "$missing" -eq 0 ]; then
  echo "OK: every class used by the frontend ($checked checked) has a CSS rule."
fi
exit "$missing"
