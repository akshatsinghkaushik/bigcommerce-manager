#!/bin/bash
# Run every chat operation against one or more local models, several times each.
#
#   scripts/eval-models.sh [-n repeats] [-o ops] <model id>...
#   scripts/eval-models.sh all
#
# A model id is one from app/src-tauri/src/models.rs (a llama.cpp catalog id),
# or an Ollama model: ollama-local:<name> for the Ollama on this computer and
# ollama-cloud:<name> for Ollama Cloud (needs OLLAMA_API_KEY in the
# environment). A llama.cpp model's file must already be in the app's models
# folder. Results go to evals/results/<model>.jsonl and a summary is printed.
# Exit code 1 means a run failed.
set -u
cd "$(dirname "$0")/.."
repeats=1
ops=""
while getopts "n:o:" flag; do
  case $flag in n) repeats=$OPTARG ;; o) ops=$OPTARG ;; *) exit 2 ;; esac
done
shift $((OPTIND - 1))

data="$HOME/Library/Application Support/bigcommerce-manager"
[ -d "$data" ] || data="${XDG_DATA_HOME:-$HOME/.local/share}/bigcommerce-manager"

models=("$@")
[ "${1:-}" = all ] && models=(qwen2.5-7b-instruct qwen3.5-4b qwen3-4b-instruct ministral-3-3b-instruct granite-4.1-3b gemma-4-e2b-it qwen3.5-9b)

export PATH="$HOME/.cargo/bin:$PATH"
cargo build --release -q || exit 2
scratch=$(mktemp -d)
server_pid=""
cleanup() {
  if [ -n "$server_pid" ]; then
    kill "$server_pid" 2>/dev/null
    wait "$server_pid" 2>/dev/null
    server_pid=""
  fi
  rm -rf "$scratch"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
export BC_STORE_URL=http://127.0.0.1:4897 BC_PROFILE="$scratch/profile" BC_SESSIONS_ROOT="$scratch/sessions" BC_RECORD=0
export BCM_SERVER_PORT=8089
mkdir -p evals/results
failed=0
for model in "${models[@]}"; do
  case "$model" in
    ollama-local:*|ollama-cloud:*) ;;
    *)
      # Only llama.cpp models need llama-server; Ollama runs its own server.
      server=$(find "$data/llama.cpp" -name llama-server -type f 2>/dev/null | head -1)
      server=${server:-$(command -v llama-server)}
      [ -n "$server" ] && [ -x "$server" ] || { echo "no llama-server: install it from the app's Settings" >&2; exit 2; }
      file="$data/models/$model.gguf"
      [ "$model" = qwen2.5-7b-instruct ] && file="$data/models/model.gguf"
      [ -f "$file" ] || { echo "$model: file missing, skipped"; failed=1; continue; }
      "$server" -m "$file" --port $BCM_SERVER_PORT --host 127.0.0.1 --jinja -c 16384 > "$scratch/$model.server.log" 2>&1 &
      server_pid=$!
      until curl -s -m 2 "http://127.0.0.1:$BCM_SERVER_PORT/health" | grep -q '"ok"'; do
        kill -0 "$server_pid" 2>/dev/null || break
        sleep 1
      done
      ;;
  esac
  slug=$(printf '%s' "$model" | tr ':' '-')
  out="$PWD/evals/results/$slug.jsonl"
  : > "$out"
  # A fresh browser profile and run per model, so one cannot upset the next.
  export BC_PROFILE="$scratch/$slug-profile" BC_SESSIONS_ROOT="$scratch/$slug-sessions"
  (cd app/src-tauri && EVAL_OUT="$out" EVAL_MODEL="$model" EVAL_ID="$model" EVAL_REPEATS="$repeats" \
    env EVAL_OPS="$ops" cargo test --release -q --test agent_evals -- --nocapture > "$PWD/../../evals/results/$slug.log" 2>&1) || failed=1
  if [ -n "$server_pid" ]; then
    kill "$server_pid" 2>/dev/null
    wait "$server_pid" 2>/dev/null
    server_pid=""
  fi
  python3 -I scripts/eval-summary.py "$out" || failed=1
done
exit $failed
