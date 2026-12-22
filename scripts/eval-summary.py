#!/usr/bin/env python3
"""Print the pass count per operation from one eval result file."""

import collections
import json
import sys

runs = [json.loads(line) for line in open(sys.argv[1]) if line.strip()]
if not runs:
    print(f"{sys.argv[1]}: no runs recorded")
    sys.exit(1)
by_op = collections.OrderedDict()
for run in runs:
    by_op.setdefault(run["op"], []).append(run)
passed = sum(r["pass"] for r in runs)
print(f"== {runs[0]['model']}: {passed}/{len(runs)} runs passed, {sum(r['secs'] for r in runs) // len(runs)}s per run")
for op, group in by_op.items():
    bad = [r for r in group if not r["pass"]]
    if bad:
        print(f"   {op}: {len(group) - len(bad)}/{len(group)}  {bad[0]['why'][:110]}  {bad[0]['tools'][:8]}")
