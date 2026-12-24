#!/bin/sh
# Fail when a set of changed files needs a change that is not in it.
#
#   scripts/check-change.sh staged
#   scripts/check-change.sh <base ref>
#
# A change touching code is not finished without a changelog line, and the docs
# must still agree with the code. CI runs this on each pull request and the
# pre-push gate on each push, so a clone that has not turned on the commit
# hook is still covered.
set -eu
cd "$(dirname "$0")/.."

# A new bullet under [Unreleased] in CHANGELOG.md, not merely a touched file.
changelog_has_entry() {
  python3 - "$1" "$2" <<'PY'
import subprocess
import sys

def show(ref):
    try:
        return subprocess.check_output(["git", "show", ref], text=True, stderr=subprocess.DEVNULL)
    except subprocess.CalledProcessError:
        return ""

def bullets(text):
    found = []
    inside = False
    for line in text.splitlines():
        if line.startswith("## ["):
            inside = line.startswith("## [Unreleased]")
            continue
        if inside and line.lstrip().startswith("- "):
            found.append(line.strip())
    return found

old = set(bullets(show(sys.argv[1])))
new = bullets(show(sys.argv[2]))
sys.exit(0 if any(bullet not in old for bullet in new) else 1)
PY
}

if [ "${1:-}" = staged ]; then
  # Validate what is actually staged, not a working tree the commit will not carry.
  tmp=$(mktemp -d)
  trap 'rm -rf "$tmp"' EXIT HUP INT TERM
  git checkout-index -a --prefix="$tmp"/
  (cd "$tmp" && python3 scripts/check-docs.py && sh scripts/sync-agents.sh --check >/dev/null)
  changed=$(git diff --cached --name-only)
  old_ref="HEAD:CHANGELOG.md"
  new_ref=":CHANGELOG.md"
else
  base="${1:?usage: check-change.sh staged | <base ref>}"
  python3 scripts/check-docs.py
  sh scripts/sync-agents.sh --check >/dev/null
  changed=$(git diff --name-only "$base"...HEAD)
  old_ref="$base:CHANGELOG.md"
  new_ref="HEAD:CHANGELOG.md"
fi

if echo "$changed" | grep -qE '^(src/|app/src/|app/src-tauri/src/)'; then
  if ! changelog_has_entry "$old_ref" "$new_ref"; then
    echo "check-change: this change touches code and does not add a line under [Unreleased] in CHANGELOG.md" >&2
    exit 1
  fi
fi
