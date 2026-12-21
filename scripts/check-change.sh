#!/bin/sh
# Fail when a set of changed files needs a change that is not in it.
#
#   scripts/check-change.sh staged
#   scripts/check-change.sh <base ref>
#
# A behaviour change is not finished without a changelog line, and the docs
# must still agree with the code. CI runs this on each pull request, so a clone
# that has not turned on the commit hook is still covered.
set -eu
cd "$(dirname "$0")/.."

python3 scripts/check-docs.py
sh scripts/sync-agents.sh --check >/dev/null

if [ "${1:-}" = staged ]; then
  changed=$(git diff --cached --name-only)
else
  changed=$(git diff --name-only "${1:?usage: check-change.sh staged | <base ref>}"...HEAD)
fi

if echo "$changed" | grep -qE '^(src/|app/src/|app/src-tauri/src/)' &&
   ! echo "$changed" | grep -q '^CHANGELOG.md$'; then
  echo "check-change: this change touches code and does not add a line to CHANGELOG.md" >&2
  exit 1
fi
