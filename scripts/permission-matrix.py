#!/usr/bin/env python3
"""Measure which permission gates what, by driving the control panel.

For each configuration below: apply the permission set to the test staff
account, probe a fixed route list as that account, and record what loaded and
which actions each page offered. The output is a matrix, one row per
configuration, plus the per-action evidence that says which permission a button
actually depends on.

    python3 scripts/permission-matrix.py                 # every configuration
    python3 scripts/permission-matrix.py --only orders_view   # one, for a fix
    python3 scripts/permission-matrix.py --list

Needs two signed-in profiles:

    ~/.local/share/bigcommerce-manager/profile          (administrator)
    ~/.local/share/bigcommerce-manager/profile-editor   (the test account)

and the test account's password at
~/.config/bigcommerce-manager/editor-profile.json (mode 600). Nothing here
prints or stores a credential anywhere else.
"""
import argparse
import json
import os
import select
import subprocess
import sys
import time
from pathlib import Path
from urllib.parse import urlparse

HOME = Path.home()
BIN = Path(__file__).resolve().parent.parent / "target/release/bigcommerce-manager"
ADMIN_PROFILE = HOME / ".local/share/bigcommerce-manager/profile"
USER_PROFILE = HOME / ".local/share/bigcommerce-manager/profile-editor"
CREDENTIALS = HOME / ".config/bigcommerce-manager/editor-profile.json"
TEST_EMAIL = "ghostlesssshell+bc-editor@gmail.com"
OUT = Path(__file__).resolve().parent.parent / "docs/features/roles/matrix"

# The probe set: representative routes from every domain, so a configuration
# that unlocks nothing is not mistaken for one that unlocks a little.
ROUTES = [
    ("orders", "/manage/orders"),
    ("orders", "/manage/orders/add-order"),
    ("customers", "/manage/customers"),
    ("customers", "/manage/customers/add"),
    ("products", "/manage/products"),
    ("products", "/manage/products/add"),
    ("products", "/manage/products/categories"),
    ("products", "/manage/products/brands"),
    ("products", "/manage/products/product-reviews"),
    ("locations", "/manage/microapps/inventory-locations-app"),
    ("products", "/manage/products/import?step=1"),
    ("products", "/manage/microapps/ng-brands/add"),
    ("settings", "/admin/users/new"),
    ("settings", "/manage/settings/users/new"),
    ("products", "/manage/products/brands/add"),
    ("settings", "/manage/microapps/inventory-settings-ui"),
    ("content", "/manage/content/pages"),
    ("content", "/manage/content/image-manager"),
    ("marketing", "/manage/marketing/promotion-manager"),
    ("marketing", "/manage/marketing/banners"),
    ("analytics", "/manage/analytics/overview"),
    ("analytics", "/manage/reports/sales-tax"),
    ("settings", "/manage/settings-list"),
    ("settings", "/manage/settings/users"),     # discriminates Manage Users
    ("settings", "/manage/microapps/tax"),      # discriminates Manage Settings / Manage Tax
    ("storefront", "/manage/storefront-manager/my-themes"),
    ("apps", "/manage/marketplace/apps/homepage"),
]

# Every permission the user form offers, so a configuration is applied by
# setting each of them explicitly rather than by pressing Select All buttons
# whose meaning depends on which groups happen to be expanded.
ALL_PERMISSIONS = [
    "Manage Orders",
    "Edit Orders",
    "Add Orders",
    "Finalize Manual Orders using Manual Payments",
    "Manage Returns",
    "Capture Funds",
    "Refund Orders",
    "Manage Customers",
    "Edit Customers",
    "Manage Reviews",
    "Edit Reviews",
    "Delete Reviews",
    "Approve Selected",
    "Manage Legacy Coupons",
    "Edit Legacy Coupons",
    "Add Legacy Coupons",
    "Delete Legacy Coupons",
    "Manage Promotions",
    "Edit Promotions",
    "Add Promotions",
    "Delete Promotions",
    "Read Channels",
    "Manage Pages",
    "Create Pages",
    "Edit Pages",
    "Delete Pages",
    "Manage Banners",
    "Manage Gift Certificates",
    "Use Image Manager",
    "View Locations",
    "Manage Products",
    "Create Products",
    "Edit Products",
    "Delete Products",
    "Download Digital Products",
    "Export Catalog Entities",
    "Product Options",
    "Manage Categories",
    "Create Categories",
    "Edit Categories",
    "Delete Categories",
    "Export Orders",
    "Delete Orders (Restorable)",
    "Delete Orders (Permanently)",
    "Restore Orders",
    "Order Messages",
    "Add a Customer",
    "Delete Customers",
    "Manage Customer Store Credit",
    "Export Customers",
    "Manage News",
    "Google Shopping Feed",
    "Google XML Sitemap",
    "Manage Brands",
    "Add Brands",
    "Edit Brands",
    "Delete Brands",
    "Export Subscribers",
    "Analytics Store Overview",
    "Product Statistics",
    "Abandoned Cart Save Attempts",
    "Order Statistics",
    "Customer Statistics",
    "Search Statistics",
    "Manage Export Templates",
    "List Products on eBay",
    "Manage Email Marketing Settings",
    "Manage Abandoned Cart Notifications",
    "List Products on Facebook",
    "Manage Shopping Comparison Sites",
    "View Inventory",
    "Edit Inventory",
    "Manage Price Lists",
    "Analytics Store Overview Report",
    "Real Time Report",
    "Merchandising Report",
    "Marketing Report",
    "Orders Report",
    "Customers Report",
    "Purchase Funnel Report",
    "Abandoned Carts Report",
    "Insights Report",
    "Carts Report",
    "Read Translations",
    "Edit Translations",
    "Delete Translations",
    "Manage Users",
    "Add Users",
    "Edit Users",
    "Delete Users",
    "Manage Form Fields",
    "Add Form Fields",
    "Edit Form Fields",
    "Delete Form Fields",
    "Manage Settings",
    "Manage Payments",
    "Manage Shipping",
    "Manage Tax Settings",
    "Manage Order Settings",
    "Manage Customer Privacy Settings",
    "Manage Abandoned Cart Settings",
    "Manage Cart Settings",
    "Import Catalog Entities",
    "Import Customers",
    "Import Tracking Numbers",
    "Store Design",
    "Design Mode",
    "Store Logs",
    "Customer Groups",
    "View Storefront During Maintenance",
    "301 Redirects",
    "Manage DNS Records",
    "Customize Order Statuses",
    "Manage Web Analytics",
    "Manage Data Warehouses",
    "Manage Customer Data Platforms",
    "Create Locations",
    "Edit Locations",
    "Delete Locations",
    "Manage Pickup Methods",
    "Read Webhooks",
    "Use Script Manager",
    "Manage Google Retail API accounts",
    "Update AI Settings",
    "View AI Settings",
    "View AI MCP Scopes Grants",
    "Create AI MCP Scopes Grants",
    "Create store-level API Accounts",
    "List store-level API Accounts",
    "Delete store-level API Accounts",
    "Launch applications",
    "Install applications",
    "Uninstall applications",
    "Create Channels",
    "Edit Channels",
    "Delete Channels",
    "Grant high-risk permissions",
    "Single Click Apps",
    "Enable WebDAV",
    "Yes, allow this user to use WebDAV",
]

# Configurations, by the labels the form actually shows.
# Which routes a permission plausibly touches, by keyword. A reverse pass grants
# one permission and probes only what it could possibly affect, which is what
# makes 140 permissions affordable instead of 140 full sweeps.
TARGETS = [
    ("order", ["/manage/orders", "/manage/orders/add-order", "/manage/orders/search",
               "/manage/orders/draft-orders", "/manage/orders/view-shipments",
               "/manage/orders/tracking-numbers?step=1"]),
    ("customer", ["/manage/customers", "/manage/customers/add", "/manage/customers/groups"]),
    ("product", ["/manage/products", "/manage/products/add", "/manage/products/categories",
                 "/manage/products/brands", "/manage/products/search"]),
    ("page", ["/manage/content/pages"]),
    ("image", ["/manage/content/image-manager"]),
    ("banner", ["/manage/marketing/banners"]),
    ("promotion", ["/manage/marketing/promotion-manager"]),
    ("coupon", ["/manage/marketing/promotion-manager"]),
    ("review", ["/manage/products/product-reviews"]),
    ("gift", ["/manage/storefront-manager/gift-certificates"]),
    ("analytics", ["/manage/analytics/overview", "/manage/reports/sales-tax"]),
    ("report", ["/manage/analytics/overview", "/manage/reports/sales-tax"]),
    ("statistics", ["/manage/analytics/overview"]),
    ("tax", ["/manage/microapps/tax"]),
    ("payment", ["/manage/microapps/payments-settings-ui"]),
    ("shipping", ["/manage/microapps/ng-shipping-manager"]),
    ("location", ["/manage/microapps/inventory-locations-app"]),
    ("pickup", ["/manage/microapps/pickup-methods"]),
    ("translation", ["/manage/microapps/localization-settings-ui"]),
    ("setting", ["/manage/settings-list", "/manage/microapps/tax"]),
    ("user", ["/manage/settings/users"]),
    ("design", ["/manage/storefront-manager/my-themes", "/manage/marketplace/themes"]),
    ("channel", ["/manage/channel-manager"]),
    ("app", ["/manage/marketplace/apps/homepage"]),
    ("import", ["/manage/products/import?step=1", "/manage/customers/import"]),
    ("export", ["/manage/products/export", "/manage/orders/export"]),
    ("script", ["/manage/script-manager"]),
    ("log", ["/manage/settings/logs", "/manage/settings-list"]),
    ("news", ["/admin/index.php?ToDo=viewNewsletter"]),
    ("categor", ["/manage/products/categories"]),
    ("brand", ["/manage/products/brands"]),
    ("shopping comparison", ["/manage/products"]),
    ("google shopping", ["/manage/products"]),
    ("xml sitemap", ["/manage/settings-list"]),
    ("maintenance", ["/manage/storefront-manager/my-themes"]),
    ("warehouse", ["/manage/settings-list"]),
    ("webhook", ["/manage/settings-list"]),
    ("form field", ["/manage/settings-list"]),
    ("single click", ["/manage/marketplace/apps/homepage"]),
    ("webdav", ["/manage/settings-list", "/manage/settings/logs"]),
    ("webdav", ["/manage/settings-list"]),
    ("api", ["/manage/settings-list", "/manage/microapps/api-accounts-ui"]),
    ("return", ["/manage/orders"]),
    ("capture", ["/manage/orders"]),
    ("approve selected", ["/manage/products/product-reviews"]),
    ("inventory", ["/manage/microapps/inventory-locations-app", "/manage/microapps/inventory-settings-ui"]),
    ("price list", ["/manage/products/pricelists"]),
    ("redirect", ["/manage/microapps/redirects?page&limit&sort&direction"]),
    ("mcp", ["/manage/microapps/ai-labs-ui/mcp-settings"]),
    ("install applications", ["/manage/marketplace/apps/homepage", "/manage/marketplace/apps/my-apps"]),
    ("launch applications", ["/manage/marketplace/apps/my-apps"]),
    ("single click apps", ["/manage/marketplace/apps/homepage"]),
    ("abandoned cart notification", ["/manage/abandoned-cart-emails"]),
    ("high-risk", ["/manage/settings/users"]),
]

# Always probed: the pages that need nothing, which is the baseline a permission
# has to beat.
BASELINE = ["/manage/settings-list", "/manage/marketplace/apps/homepage"]


def routes_for(permission):
    """The routes a single permission could plausibly reach, plus the baseline."""
    low = permission.lower()
    out = list(BASELINE)
    for keyword, routes in TARGETS:
        if keyword in low:
            for route in routes:
                if route not in out:
                    out.append(route)
    return [(route.strip("/").split("/")[1], route) for route in out]


CONFIGS = {
    "none": [],
    "orders_view": ["Manage Orders"],
    "orders_modify": ["Manage Orders", "Edit Orders", "Add Orders"],
    "orders_refund": ["Manage Orders", "Edit Orders", "Capture Funds", "Refund Orders"],
    "customers_view": ["Manage Customers"],
    "customers_modify": ["Manage Customers", "Edit Customers", "Add a Customer"],
    "products_view": ["Manage Products"],
    "products_modify": ["Manage Products", "Create Products", "Edit Products"],
    "content": ["Manage Pages", "Create Pages", "Edit Pages", "Manage Banners", "Use Image Manager"],
    "marketing": ["Manage Promotions", "Edit Promotions", "Add Promotions", "Manage Banners"],
    "analytics": ["Analytics Store Overview", "Search Statistics", "Order Statistics"],
    "settings": ["Manage Settings"],
    "users": ["Manage Users", "Add Users", "Edit Users"],
    # The four permission groups the form shows, so a family can be screened
    # before 140 single-permission passes are worth running.
    "group_sales_staff": ALL_PERMISSIONS[
        ALL_PERMISSIONS.index("Manage Orders"):ALL_PERMISSIONS.index("View Locations") + 1
    ],
    "group_sales_manager": ALL_PERMISSIONS[
        ALL_PERMISSIONS.index("Manage Products"):ALL_PERMISSIONS.index("Delete Translations") + 1
    ],
    "group_system_admin": ALL_PERMISSIONS[
        ALL_PERMISSIONS.index("Manage Users"):ALL_PERMISSIONS.index("View AI Settings") + 1
    ],
    "group_high_risk": ALL_PERMISSIONS[ALL_PERMISSIONS.index("View AI MCP Scopes Grants"):],
    # View/modify pairs, so the action-level gate can be diffed per domain.
    "brands_view": ["Manage Brands"],
    "brands_modify": ["Manage Brands", "Add Brands", "Edit Brands"],
    "categories_view": ["Manage Products", "Manage Categories"],
    "categories_modify": ["Manage Products", "Manage Categories", "Create Categories", "Edit Categories"],
    "users_view": ["Manage Users"],
    "users_modify": ["Manage Users", "Add Users", "Edit Users"],
    "promotions_view": ["Manage Promotions"],
    "promotions_modify": ["Manage Promotions", "Add Promotions", "Edit Promotions"],
    "pages_view": ["Manage Pages"],
    "pages_modify": ["Manage Pages", "Create Pages", "Edit Pages"],
    "locations_view": ["View Locations"],
    "locations_modify": ["View Locations", "Create Locations", "Edit Locations"],
    "inventory_view": ["View Inventory"],
    "inventory_modify": ["View Inventory", "Edit Inventory"],
    "reviews_view": ["Manage Reviews"],
    "reviews_modify": ["Manage Reviews", "Edit Reviews", "Approve Selected"],
    "categories_only": ["Manage Products", "Manage Categories"],
    "analytics_reports": ["Analytics Store Overview Report", "Real Time Report", "Orders Report"],
    "design": ["Design Mode", "Store Design"],
    "tax_only": ["Manage Tax Settings"],
    "banners_only": ["Manage Banners"],
    # Last, so the account is left in the state the role documentation describes.
    "content_editor": [
        "Manage Products", "Create Products", "Edit Products", "Product Options", "Manage Categories",
        "Create Categories", "Edit Categories", "Manage Brands", "Add Brands", "Edit Brands",
        "Manage Pages", "Create Pages", "Edit Pages", "Manage Banners", "Use Image Manager",
    ],
}


class Session:
    """One MCP server process, driven over stdio."""

    def __init__(self, profile):
        self.profile = profile
        env = dict(os.environ, BC_PROFILE=str(profile), BC_RECORD="0", BC_SESSION_LABEL="matrix", BC_FAST="1")
        self.p = subprocess.Popen(
            [str(BIN)], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, bufsize=1, env=env
        )
        self.n = 1
        self.dead = False
        self.send(
            {
                "jsonrpc": "2.0",
                "id": 1,
                "method": "initialize",
                "params": {
                    "protocolVersion": "2025-06-18",
                    "capabilities": {},
                    "clientInfo": {"name": "matrix", "version": "1"},
                },
            }
        )
        ready, _, _ = select.select([self.p.stdout], [], [], 90)
        if not ready:
            self.dead = True
            try:
                self.p.kill()
            except Exception:
                pass
            return
        self.p.stdout.readline()
        self.dead = False
        self.p.stdin.write(json.dumps({"jsonrpc": "2.0", "method": "notifications/initialized"}) + "\n")
        self.p.stdin.flush()

    def send(self, obj):
        self.p.stdin.write(json.dumps(obj) + "\n")
        self.p.stdin.flush()

    def _fail(self):
        self.dead = True
        try:
            self.p.kill()
        except Exception:
            pass

    def call(self, name, args=None, timeout=120):
        if self.dead:
            return "ERR session dead"
        self.n += 1
        rid = self.n
        try:
            self.send(
                {"jsonrpc": "2.0", "id": rid, "method": "tools/call", "params": {"name": name, "arguments": args or {}}}
            )
        except Exception as exc:
            self._fail()
            return f"ERR write failed: {exc}"
        # A dead server leaves the pipe open and readline blocks for ever, which
        # is how a long run used to wedge halfway through. Match response ids so
        # a delayed reply cannot be read as the answer to the next request.
        deadline = time.monotonic() + timeout
        while True:
            remaining = deadline - time.monotonic()
            if remaining <= 0:
                self._fail()
                return "ERR timeout"
            ready, _, _ = select.select([self.p.stdout], [], [], remaining)
            if not ready:
                self._fail()
                return "ERR timeout"
            line = self.p.stdout.readline()
            if not line:
                self.dead = True
                return "ERR no reply"
            try:
                reply = json.loads(line)
            except Exception:
                continue
            if reply.get("id") != rid:
                continue
            if "error" in reply:
                return "ERR " + str(reply["error"])[:200]
            result = reply.get("result") or {}
            content = result.get("content") or []
            text = content[0].get("text", "") if content else ""
            return ("ERR " if result.get("isError") else "") + text

    def close(self):
        try:
            self.call("bc_session", {"action": "stop"}, timeout=20)
        except Exception:
            pass
        try:
            self.p.stdin.close()
            self.p.wait(timeout=20)
        except Exception:
            self.p.kill()
        # A browser left running by the last config is what the next one
        # attaches to, and it is already half dead.
        subprocess.run(
            ["pkill", "-f", f"user-data-dir={self.profile}"], capture_output=True
        )
        import time as _t
        _t.sleep(1)


def apply_failed(applied):
    """True when applying the permission set did not complete."""
    if not isinstance(applied, dict):
        return True
    return (
        not applied.get("ok", False)
        or str(applied.get("apply", "")).startswith("ERR")
        or str(applied.get("save", "")).startswith("ERR")
    )


def sign_in(session):
    """Sign the test profile in and verify it; raise RuntimeError on failure."""
    try:
        creds = json.loads(CREDENTIALS.read_text())
    except Exception as exc:
        raise RuntimeError(f"cannot read test account credentials: {exc}")
    steps = [
        ("bc_goto", {"path": "https://login.bigcommerce.com/login"}, 60),
        ("bc_type", {"text": "Email", "value": creds["email"]}, 60),
        ("bc_type", {"text": "Password", "value": creds["password"]}, 60),
        ("bc_click", {"text": "commit"}, 60),
    ]
    for tool, args, timeout in steps:
        r = session.call(tool, args, timeout=timeout)
        if r.startswith("ERR"):
            raise RuntimeError(f"sign in failed at {tool}: {r[:120]}")
        if tool == "bc_click":
            time.sleep(8)
    status = session.call("bc_login", {"action": "status"}, timeout=60)
    if status.startswith("ERR"):
        raise RuntimeError(f"sign in status failed: {status[:120]}")
    try:
        signed = json.loads(status).get("signedIn")
    except Exception:
        signed = None
    if signed is not True:
        raise RuntimeError(f"test account is not signed in: {status[:160]}")


def apply_permissions(session, perms):
    """Set the test account's permission checkboxes to exactly `perms`."""
    # The menu is a popover: it can close between opening it and picking Edit,
    # and the page itself can still be mounting. Try the whole approach again.
    opened = False
    for _ in range(3):
        session.call("bc_goto", {"path": "/manage/settings/users"})
        q = session.call("bc_query", {"selector": "table tbody tr", "limit": 200})
        try:
            rows = json.loads(q).get("rows", [])
        except Exception:
            rows = []
        row = next(
            (i for i, r in enumerate(rows) if TEST_EMAIL.lower() in str(r.get("text", "")).lower()),
            None,
        )
        if row is None:
            continue
        buttons = session.call(
            "bc_query", {"selector": f"table tbody tr:nth-child({row + 1}) button", "limit": 20}
        )
        try:
            btns = json.loads(buttons).get("rows", [])
        except Exception:
            btns = []
        idx = next((i for i, b in enumerate(btns) if "options" in str(b.get("text", "")).lower()), None)
        if idx is None:
            continue
        target = f"table tbody tr:nth-child({row + 1}) button"
        if len(btns) > 1:
            target += f":nth-of-type({idx + 1})"
        if session.call("bc_click", {"selector": target}).startswith("ERR"):
            continue
        clicked = session.call("bc_click", {"text": "Edit"})
        if not clicked.startswith("ERR"):
            opened = True
            break
    if not opened:
        return "edit: could not open the test account"
    session.call("bc_wait", {"text": "Permissions", "timeoutMs": 15000})
    # Verify the edit form belongs to the configured test account before editing.
    form = session.call("bc_query", {"selector": "input", "limit": 100})
    try:
        values = [str(r.get("value") or "").strip().lower() for r in json.loads(form).get("rows", [])]
    except Exception:
        values = []
    if TEST_EMAIL.lower() not in values:
        text = session.call("bc_page", {"mode": "text", "limit": 2000})
        if TEST_EMAIL.lower() not in text.lower():
            return "edit: opened an account other than the test account"
    # Every permission group starts collapsed, and a checkbox inside a collapsed
    # group cannot be clicked. Expanding first is the difference between setting
    # the set and setting the half of it that happened to be visible.
    for _ in range(8):
        if session.call("bc_click", {"text": "Expand"}).startswith("ERR"):
            break
    # One pass for the whole set. A round trip per checkbox drifts: the list
    # re-renders under the clicks and the wrong boxes end up toggled.
    on = [p for p in ALL_PERMISSIONS if p in perms]
    off = [p for p in ALL_PERMISSIONS if p not in perms]
    applied = session.call("bc_check_many", {"on": on, "off": off})
    session.call("bc_scroll", {"direction": "bottom"})
    saved = session.call("bc_click", {"text": "Save"})
    ok = (not applied.startswith("ERR") and not saved.startswith("ERR")
          and bool(applied.strip()) and bool(saved.strip()))
    return {"ok": ok, "apply": applied[:200], "save": saved[:60]}


def actions_of(page_text):
    """Named buttons and links in the content frame, from a formatted scan."""
    out = []
    for line in page_text.split("\n"):
        parts = line.split()
        if len(parts) < 3 or not parts[0].isdigit():
            continue
        if parts[1] not in ("button", "link"):
            continue
        name = line.split('"')[1] if '"' in line else ""
        if name and "Skip to" not in name:
            out.append(name)
    return out[:200]


def probe(profile, routes):
    """Visit each route as whoever this profile is, and record the result."""
    # A browser left by the previous configuration gets attached to instead of a
    # fresh one, and it is already half dead.
    subprocess.run(["pkill", "-f", f"user-data-dir={profile}"], capture_output=True)
    import time as _t
    _t.sleep(1)
    session = Session(profile)
    if session.dead:
        return {path: {"area": area, "state": "error", "detail": "session dead"} for area, path in routes}
    try:
        sign_in(session)
    except RuntimeError:
        session.close()
        raise
    results = {}
    for area, path in routes:
        r = session.call("bc_goto", {"path": path}, timeout=60)
        landed = ""
        try:
            landed = json.loads(r).get("url", "")
        except Exception:
            pass
        if r.startswith("ERR"):
            results[path] = {"area": area, "state": "error", "detail": r[:120]}
            continue
        page = session.call("bc_page", {"mode": "elements", "max": 120}, timeout=40)
        if page.startswith("ERR"):
            results[path] = {"area": area, "state": "error", "detail": page[:120]}
            continue
        # A refused route answers on the same URL with an error page, so the URL
        # proves nothing. The page does.
        body = page.lower()
        refused = (
            "not found" in body.split("elements")[0]
            or "do not have permission" in body
            or "account is inactive" in body
            or "you don't have permission" in body
        )
        landed_path = urlparse(landed).path.rstrip("/") or "/"
        want_path = path.split("?")[0].split("#")[0].rstrip("/") or "/"
        same_url = landed_path == want_path
        if refused:
            state = "refused"
        elif not same_url:
            state = "redirected"
        else:
            state = "reached"
        row_actions = []
        if state == "reached":
            for line in page.split("\n"):
                parts = line.split()
                if len(parts) < 3 or not parts[0].isdigit():
                    continue
                if parts[1] not in ("button", "link", "checkbox"):
                    continue
                row_actions.append(line.strip())
        results[path] = {
            "area": area,
            "state": state,
            "landed": landed,
            "actions": actions_of(page) if state == "reached" else [],
            "rows": len(row_actions),
        }
    session.close()
    return results


def reverse(args):
    """One permission at a time: what page it opens, and what actions appear.

    This is the direction that answers "what does this permission mean", rather
    than "which permission does this page need".
    """
    out_dir = OUT / "reverse"
    out_dir.mkdir(parents=True, exist_ok=True)
    # A permission whose name maps to no probed route cannot open one, so it is
    # recorded as unmapped rather than spending a run proving it. That is a
    # statement about the probe set, and the report says so.
    unmapped = [p for p in ALL_PERMISSIONS if len(routes_for(p)) <= len(BASELINE)]
    (out_dir / "_unmapped.json").write_text(json.dumps(unmapped, indent=2))
    perms = [
        p
        for p in ALL_PERMISSIONS
        if len(routes_for(p)) > len(BASELINE)
        and not (args.resume and (out_dir / f"{slug(p)}.json").exists())
    ]
    if args.only:
        perms = [p for p in ALL_PERMISSIONS if p == args.only] or [args.only]
    admin = Session(ADMIN_PROFILE)
    for index, perm in enumerate(perms):
        # The admin session is long lived by design, but a run this long outlives
        # one browser: recycle it every ten permissions.
        if index and index % 10 == 0:
            admin.close()
            admin = Session(ADMIN_PROFILE)
        routes = routes_for(perm)
        applied = apply_permissions(admin, [perm])
        failed = apply_failed(applied)
        if failed:
            admin.close()
            admin = Session(ADMIN_PROFILE)
            applied = apply_permissions(admin, [perm])
        if apply_failed(applied):
            print(f"stopping: permissions were not applied for {perm}: {str(applied)[:160]}", file=sys.stderr, flush=True)
            admin.close()
            return 1
        try:
            results = probe(USER_PROFILE, routes)
        except RuntimeError as exc:
            print(f"stopping: sign-in failed after applying {perm}: {exc}", file=sys.stderr, flush=True)
            admin.close()
            return 1
        opened = {path: r for path, r in results.items() if r["state"] == "reached" and path not in BASELINE}
        print(f"{perm:<45} opened {len(opened)}: {', '.join(opened) or '-'}", flush=True)
        (out_dir / f"{slug(perm)}.json").write_text(
            json.dumps({"permission": perm, "routes": results, "opened": list(opened)}, indent=2)
        )
    admin.close()
    return 0


def row_probe(config, route):
    """Count the controls that live inside table rows on one list page.

    A per-row approve or edit control is invisible to a page-level action probe,
    because the same page offers the same toolbar either way.
    """
    import json as _json

    admin = Session(ADMIN_PROFILE)
    applied = apply_permissions(admin, CONFIGS[config])
    print("applied:", str(applied)[:120], flush=True)
    if apply_failed(applied):
        print(f"stopping: permissions were not applied for {config}", file=sys.stderr, flush=True)
        admin.close()
        return 1
    session = Session(USER_PROFILE)
    try:
        sign_in(session)
    except RuntimeError as exc:
        print(f"stopping: sign-in failed after applying {config}: {exc}", file=sys.stderr, flush=True)
        session.close()
        admin.close()
        return 1
    session.call("bc_goto", {"path": route}, timeout=60)
    counts = {}
    for label, selector in [
        ("rows", "table tbody tr"),
        ("rowCheckboxes", "table tbody tr input[type=checkbox]"),
        ("rowButtons", "table tbody tr button, table tbody tr a"),
    ]:
        r = session.call("bc_query", {"selector": selector, "limit": 200}, timeout=40)
        try:
            counts[label] = len(_json.loads(r)["rows"])
        except Exception:
            counts[label] = None
    print(config, route, counts, flush=True)
    session.close()
    admin.close()
    return 0


def slug(text):
    return "".join(c.lower() if c.isalnum() else "-" for c in text).strip("-")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--only", help="run one configuration by name")
    ap.add_argument("--list", action="store_true")
    ap.add_argument("--login", action="store_true", help="sign the test profile in before probing")
    ap.add_argument("--resume", action="store_true", help="skip configurations already recorded")
    ap.add_argument("--reverse", action="store_true", help="grant one permission at a time and record what it opens")
    ap.add_argument("--set-only", metavar="PERM,PERM,...",
                    help="apply this exact permission set and exit")
    ap.add_argument("--rows", nargs=2, metavar=("CONFIG", "ROUTE"),
                    help="count per-row controls on a list page under one configuration")
    args = ap.parse_args()
    if args.set_only:
        perms = [x.strip() for x in args.set_only.split(",") if x.strip()]
        admin = Session(ADMIN_PROFILE)
        applied = apply_permissions(admin, perms)
        admin.close()
        print(str(applied)[:160])
        return 1 if apply_failed(applied) else 0
    if args.rows:
        return row_probe(args.rows[0], args.rows[1])
    if args.reverse:
        return reverse(args)
    if args.list:
        print("\n".join(f"{k}: {', '.join(v) or '(none)'}" for k, v in CONFIGS.items()))
        return 0

    names = [args.only] if args.only else list(CONFIGS)
    if args.resume and not args.only:
        names = [n for n in names if not (OUT / f"{n}.json").exists()]
    OUT.mkdir(parents=True, exist_ok=True)
    if args.login:
        session = Session(USER_PROFILE)
        try:
            sign_in(session)
            print("signed in")
        except RuntimeError as exc:
            print(str(exc), file=sys.stderr)
            session.close()
            return 1
        session.close()

    admin = Session(ADMIN_PROFILE)
    for name in names:
        perms = CONFIGS[name]
        print(f"\n== {name}: {', '.join(perms) or '(none)'}")
        applied = apply_permissions(admin, perms)
        failed = apply_failed(applied)
        if failed:
            # The admin session died mid-run: start a new one and retry once.
            admin.close()
            admin = Session(ADMIN_PROFILE)
            applied = apply_permissions(admin, perms)
        print("   applied:", applied, flush=True)
        if apply_failed(applied):
            print(f"   stopping: permissions were not applied for {name}: {str(applied)[:160]}", file=sys.stderr, flush=True)
            admin.close()
            return 1
        try:
            results = probe(USER_PROFILE, ROUTES)
        except RuntimeError as exc:
            print(f"   stopping: sign-in failed after applying {name}: {exc}", file=sys.stderr, flush=True)
            admin.close()
            return 1
        reached = sum(1 for r in results.values() if r["state"] == "reached")
        print(f"   reached {reached} of {len(ROUTES)}")
        (OUT / f"{name}.json").write_text(
            json.dumps({"config": name, "permissions": perms, "routes": results}, indent=2)
        )
    admin.close()
    print(f"\nwrote {OUT}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
