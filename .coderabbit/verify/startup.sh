#!/usr/bin/env bash
# Builds the pull request checkout and serves the app window in mock mode.
#
# http://localhost:4183/?mock=1 renders the real markup, styles and script on
# fixed data, the same way the UI tests and the documentation GIFs do, so the
# Verify tester can drive every app feature without a store sign-in.
set -euo pipefail
export PATH="$HOME/.cargo/bin:$PATH"

cargo build --release -q

cd app
if [ ! -d node_modules ] || [ package-lock.json -nt node_modules/.package-lock.json ]; then
  npm ci --no-audit --no-fund
fi
npx vite build >/dev/null

nohup node node_modules/vite/bin/vite.js preview --host 127.0.0.1 --port 4183 --strictPort > /tmp/bcm-app.log 2>&1 &
APP_PID=$!
for _ in $(seq 1 30); do
  if curl -fsS http://127.0.0.1:4183/ >/dev/null 2>&1; then
    echo "BigCommerce Manager UI ready at http://127.0.0.1:4183/?mock=1 (pid $APP_PID)"
    exit 0
  fi
  sleep 1
done
cat /tmp/bcm-app.log >&2
exit 1
