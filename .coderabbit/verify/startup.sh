#!/usr/bin/env bash
# Builds the pull request checkout and serves the app window in mock mode.
#
# http://localhost:5183/?mock=1 renders the real markup, styles and script on
# fixed data, the same way the UI tests and the documentation GIFs do, so the
# Verify tester can drive every app feature without a store sign-in.
set -euo pipefail
export PATH="$HOME/.cargo/bin:$PATH"
port=5183

# Reject a port already serving another process before starting the preview;
# --strictPort would exit while the readiness check below hit the old listener.
if ! python3 - "$port" <<'PY'
import socket, sys
port = int(sys.argv[1])
s = socket.socket()
s.settimeout(1)
if s.connect_ex(("127.0.0.1", port)) == 0:
    sys.exit(0)  # something is listening: occupied
s.close()
s = socket.socket()
s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
try:
    s.bind(("127.0.0.1", port))
except OSError:
    sys.exit(0)
sys.exit(1)
PY
then
  echo "port $port is already in use" >&2
  exit 1
fi

cargo build --release -q

cd app
if [ ! -d node_modules ] || [ package-lock.json -nt node_modules/.package-lock.json ]; then
  npm ci --no-audit --no-fund
fi
npx vite build >/dev/null

nohup node node_modules/vite/bin/vite.js preview --host 127.0.0.1 --port "$port" --strictPort > /tmp/bcm-app.log 2>&1 &
APP_PID=$!
for _ in $(seq 1 30); do
  if ! kill -0 "$APP_PID" 2>/dev/null; then
    echo "preview exited before becoming ready" >&2
    cat /tmp/bcm-app.log >&2
    exit 1
  fi
  if curl -fsS "http://127.0.0.1:$port/" >/dev/null 2>&1; then
    echo "BigCommerce Manager UI ready at http://127.0.0.1:$port/?mock=1 (pid $APP_PID)"
    exit 0
  fi
  sleep 1
done
kill "$APP_PID" 2>/dev/null || true
cat /tmp/bcm-app.log >&2
exit 1
