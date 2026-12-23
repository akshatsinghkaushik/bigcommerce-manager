#!/usr/bin/env bash
# Exits 0 once the mock-mode app window answers on port 5183.
set -euo pipefail
curl -fsS http://127.0.0.1:5183/ >/dev/null
