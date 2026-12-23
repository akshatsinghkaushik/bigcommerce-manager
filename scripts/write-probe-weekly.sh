#!/bin/sh
# Weekly proof that a modify permission still gates a real write.
# Installed as com.akshat.bigcommerce-write-probe by scripts/install-write-probe-job.sh.
set -u
ROOT="${BC_REPO:-$HOME/Code/bigcommerce-manager}"
LOG="$HOME/Library/Logs/bigcommerce-write-probe.log"
mkdir -p "$(dirname "$LOG")"
echo "== $(date -u +%FT%TZ) ==" >>"$LOG"
python3 -u "$ROOT/scripts/write-probe.py" >>"$LOG" 2>&1
status=$?
echo >>"$LOG"
exit $status
