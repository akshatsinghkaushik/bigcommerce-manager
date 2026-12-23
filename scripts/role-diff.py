#!/usr/bin/env python3
"""Diff two inventories and report what a role cannot reach.

    python3 scripts/role-diff.py docs/features/_inventory.json \
        docs/features/roles/content-editor/_inventory.json

Prints a markdown section: denied routes, allowed routes, and the counts. The
denied list is the answer to "what can this role do", because the control panel
hides what a role may not have.
"""
import json
import sys
from urllib.parse import urlparse


def load(path):
    with open(path) as fh:
        return json.load(fh)


def reachable(page):
    """Supported, and the page it landed on is the page asked for.

    A denied route often redirects to the dashboard, which loads perfectly well;
    counting that as reachable would overstate what the role can do.
    """
    if page.get("status") != "[Supported]":
        return False
    url = urlparse(page.get("url") or "").path.rstrip("/") or "/"
    want = urlparse(page.get("path", "")).path.rstrip("/") or "/"
    aliases = {
        ("/manage/products/shared-product-options", "/manage/products/shared-product-options/variant"),
        ("/manage/microapps/store-profile-ui", "/manage/settings/store-profile"),
        ("/manage/analytics/insights", "/manage/analytics/insights-purchase"),
    }
    return url == want or (want, url) in aliases


def by_path(doc):
    out = {}
    for section in doc.get("sections", []):
        for page in section.get("pages", []):
            out[page["path"]] = (section.get("section", ""), page)
    return out


def main(argv):
    if len(argv) != 3:
        print(__doc__)
        return 2
    base, role = by_path(load(argv[1])), by_path(load(argv[2]))
    denied = sorted(p for p in base if p not in role or not reachable(role[p][1]))
    allowed = sorted(p for p in base if p not in denied)
    print(f"# Role diff\n")
    print(f"- administrator routes: {len(base)}")
    print(f"- reachable by this role: {len(allowed)}")
    print(f"- denied: {len(denied)}\n")
    print("## Denied\n")
    for path in denied:
        section, page = base[path]
        print(f"- `{path}` ({section} / {page.get('title', '')})")
    print("\n## Reachable\n")
    for path in allowed:
        section, page = base[path]
        print(f"- `{path}` ({section} / {page.get('title', '')})")
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv))
