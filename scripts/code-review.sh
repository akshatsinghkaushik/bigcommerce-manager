#!/bin/sh
# The pre-push code review gate (docs/agents/skills/code-review.md).
#
#   scripts/code-review.sh [base [branch [pushed_repo]]]
#
# base defaults to origin/main (or main). The pre-push hook passes the remote's
# old sha when it is an ancestor of HEAD, otherwise the default base, so only
# the outgoing changes are checked and reviewed, including after a rebase.
# branch is the pushed destination branch and pushed_repo its owner/name; the
# thread check uses their open PR. The working tree must match HEAD: the gate
# reviews the outgoing commits.
set -eu
cd "$(dirname "$0")/.."

if [ -n "$(git status --porcelain)" ]; then
  echo "code-review: commit or stash the working tree first; the gate reviews the outgoing commits" >&2
  exit 1
fi
start_head=$(git rev-parse HEAD)

default_base=""
if git rev-parse --verify -q origin/main >/dev/null; then
  default_base=origin/main
elif git rev-parse --verify -q main >/dev/null; then
  default_base=main
fi

base="${1:-}"
if [ -z "$base" ]; then
  base="$default_base"
fi
if [ -z "$base" ]; then
  echo "code-review: give a base ref" >&2
  exit 1
fi
base=$(git merge-base "$base" HEAD)

echo "code-review: checks against $base"
sh scripts/check-change.sh "$base"
cargo test --quiet -- --test-threads=1
node --test tests/probe.test.mjs
node --test tests/scripts.test.mjs
# The app's bundle resource is git-ignored and built from the release binary.
cargo build --release --quiet
(cd app && node scripts/stage-manager.mjs >/dev/null)
(cd app/src-tauri && cargo test --quiet -- --test-threads=1)
if [ -n "$(git diff --name-only "$base"...HEAD -- app/src app/tests app/public app/index.html app/vite.config.js app/package.json app/package-lock.json)" ]; then
  (cd app && npx vite build >/dev/null && node --test tests/ui.test.mjs)
fi

if ! command -v coderabbit >/dev/null 2>&1; then
  echo "code-review: the coderabbit CLI is missing; install it and sign in, or get the user's explicit ok to set BCM_SKIP_REVIEW=1" >&2
  exit 1
fi
echo "code-review: CodeRabbit review at minor and above"
review_once() {
  coderabbit review --agent --gate minor --committed --base-commit "$base"
}
status=0
review_once || status=$?
if [ "$status" = 1 ]; then
  # Exit 2 means findings; exit 1 is a transport or service error, retried once.
  echo "code-review: CodeRabbit review failed (exit $status), retrying once" >&2
  status=0
  review_once || status=$?
fi
if [ "$status" -ne 0 ]; then
  echo "code-review: CodeRabbit review failed (exit $status)" >&2
  exit "$status"
fi
state_ok() {
  [ "$(git rev-parse HEAD)" = "$start_head" ] && [ -z "$(git status --porcelain)" ]
}
if ! state_ok; then
  echo "code-review: HEAD or the working tree changed during the gate; re-run it" >&2
  exit 1
fi

# A pull request's open CodeRabbit threads are review issues too. The check
# fails closed: a state it cannot determine is not reported as clean.
if ! command -v gh >/dev/null 2>&1; then
  echo "code-review: gh is missing, so the review-thread check cannot run" >&2
  exit 1
fi
if ! gh auth status >/dev/null 2>&1; then
  echo "code-review: gh is not signed in, so the review-thread check cannot run" >&2
  exit 1
fi

if [ "$#" -ge 3 ]; then
  pushed_repo="$3"
else
  pushed_repo=$(gh repo view --json nameWithOwner --jq '.nameWithOwner' 2>/dev/null || true)
fi
if [ -z "$pushed_repo" ]; then
  echo "code-review: could not resolve the pushed repository; pass owner/name or sign in to gh" >&2
  exit 1
fi
pushed_owner=${pushed_repo%/*}
pushed_name=${pushed_repo#*/}
# A fork's pull requests live in its upstream (base) repository.
if ! base_repo=$(gh api "repos/$pushed_repo" --jq '.parent.full_name // .full_name' 2>/dev/null); then
  echo "code-review: could not resolve the base repository of $pushed_repo" >&2
  exit 1
fi
if [ -z "$base_repo" ]; then
  echo "code-review: could not resolve the base repository of $pushed_repo" >&2
  exit 1
fi
base_owner=${base_repo%/*}
base_name=${base_repo#*/}
if [ "$#" -ge 2 ]; then
  branch="$2"
else
  branch=$(git branch --show-current)
fi
tmpdir=$(mktemp -d)
trap 'rm -rf "$tmpdir"' EXIT HUP INT TERM
# A pull request can live in the pushed repository (fork-local) or in its
# upstream (fork to upstream); search both and keep every matching open PR.
matches="$tmpdir/matches"
: > "$matches"
if [ -n "$branch" ]; then
  searched=""
  for search_repo in "$pushed_repo" "$base_repo"; do
    case " $searched " in
      *" $search_repo "*) continue ;;
    esac
    searched="$searched $search_repo"
    # Filter by head branch on the server and paginate every page, so a large
    # list cannot hide the matching PR.
    if ! gh api --paginate -X GET "repos/$search_repo/pulls" \
      -f state=open -f head="$pushed_owner:$branch" -f per_page=100 \
      --jq '.[] | [.number, (.head.repo.full_name // ""), (.head.ref // "")] | @tsv' \
      > "$tmpdir/prs.tsv" 2>"$tmpdir/prs.err"; then
      echo "code-review: could not check the open pull request for $branch in $search_repo: $(cat "$tmpdir/prs.err")" >&2
      exit 1
    fi
    # Match the pushed head repository (owner/name case-insensitively) and the
    # branch (case-sensitive, as git is) as data.
    if ! python3 - "$tmpdir/prs.tsv" "$branch" "$pushed_repo" "$search_repo" >> "$matches" <<'PY'
import sys
branch = sys.argv[2]
pushed = sys.argv[3].lower()
search_repo = sys.argv[4]
for line in open(sys.argv[1], encoding="utf-8"):
    parts = line.rstrip("\n").split("\t")
    if len(parts) != 3:
        continue
    number, head_repo, head_ref = parts
    if head_ref == branch and head_repo.lower() == pushed:
        print(search_repo, number)
PY
    then
      echo "code-review: could not read the open pull request list for $search_repo" >&2
      exit 1
    fi
  done
fi
while read -r match_repo pr; do
  [ -n "${match_repo:-}" ] && [ -n "${pr:-}" ] || continue
  match_owner=${match_repo%/*}
  match_name=${match_repo#*/}
  query="query(\$endCursor: String) { repository(owner: \"$match_owner\", name: \"$match_name\") { pullRequest(number: $pr) { reviewThreads(first: 100, after: \$endCursor) { pageInfo { hasNextPage endCursor } nodes { isResolved comments(first: 1) { nodes { author { login } } } } } } } }"
  threads="$tmpdir/threads"
  if ! gh api graphql --paginate -f query="$query" \
    --jq '[.data.repository.pullRequest.reviewThreads.nodes[] | select(.isResolved==false and .comments.nodes[0].author.login=="coderabbitai")] | length' > "$threads" 2>/dev/null; then
    echo "code-review: the review-thread query for $match_repo#$pr failed; refusing to report clean" >&2
    exit 1
  fi
  open=$(awk '{ total += $1 } END { print total + 0 }' "$threads")
  if [ "$open" -gt 0 ]; then
    echo "code-review: $match_repo PR #$pr has $open unresolved CodeRabbit thread(s); fix and resolve them first" >&2
    exit 1
  fi
done < "$matches"

if ! state_ok; then
  echo "code-review: HEAD or the working tree changed during the gate; re-run it" >&2
  exit 1
fi
echo "code-review: clean"
