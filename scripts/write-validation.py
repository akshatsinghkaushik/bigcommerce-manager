#!/usr/bin/env python3
"""Prove a modify permission by doing the thing, then undoing it.

A UI probe can only see that a control is absent. It cannot prove the server
would refuse the action, because with the control hidden there is no path to
attempt it. This script does the one thing that settles it: creates a record as
a role that should be allowed, confirms it exists, then deletes it as a role
that holds the delete permission.

    python3 scripts/write-validation.py --dry-run     # print the plan
    python3 scripts/write-validation.py               # do it

It only ever touches records it created, named with a timestamp, and it removes
them at the end. Run it on a scratch store.
"""
import argparse
import json
import os
import select
import subprocess
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)

BIN = os.path.join(HERE, "..", "target/release/bigcommerce-manager")
ADMIN = os.path.expanduser("~/.local/share/bigcommerce-manager/profile")
USER = os.path.expanduser("~/.local/share/bigcommerce-manager/profile-editor")
CREDS = os.path.expanduser("~/.config/bigcommerce-manager/editor-profile.json")

# Permission sets the run needs. The harness owns the knowledge of labels.
CREATE_SET = ["Manage Brands", "Add Brands", "Edit Brands"]
DELETE_SET = ["Manage Brands", "Delete Brands"]
RESTORE_SET = [
    "Manage Products", "Create Products", "Edit Products", "Product Options", "Manage Categories",
    "Create Categories", "Edit Categories", "Manage Brands", "Add Brands", "Edit Brands",
    "Manage Pages", "Create Pages", "Edit Pages", "Manage Banners", "Use Image Manager",
]
# The delete confirmation sits outside the DOM; its OK button is at this
# fraction of a 1440x900 viewport.
OK_AT = (0.832, 0.314)


def mcpserver(profile):
    env = dict(os.environ, BC_PROFILE=profile, BC_RECORD="0", BC_SESSION_LABEL="write-validation", BC_FAST="1")
    p = subprocess.Popen([BIN], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, bufsize=1, env=env)
    state = {"n": 1, "dead": False}
    p.stdin.write(json.dumps({"jsonrpc": "2.0", "id": 1, "method": "initialize",
                              "params": {"protocolVersion": "2025-06-18", "capabilities": {},
                                         "clientInfo": {"name": "write-validation", "version": "1"}}}) + "\n")
    p.stdin.flush()
    ready, _, _ = select.select([p.stdout], [], [], 90)
    if not ready:
        state["dead"] = True
        p.kill()
    else:
        p.stdout.readline()
        p.stdin.write(json.dumps({"jsonrpc": "2.0", "method": "notifications/initialized"}) + "\n")
        p.stdin.flush()

    def fail():
        state["dead"] = True
        try:
            p.kill()
        except Exception:
            pass

    def call(name, args=None, timeout=90):
        if state["dead"]:
            return "ERR session dead"
        state["n"] += 1
        rid = state["n"]
        try:
            p.stdin.write(json.dumps({"jsonrpc": "2.0", "id": rid, "method": "tools/call",
                                      "params": {"name": name, "arguments": args or {}}}) + "\n")
            p.stdin.flush()
        except Exception as exc:
            fail()
            return f"ERR write failed: {exc}"
        deadline = time.monotonic() + timeout
        while True:
            remaining = deadline - time.monotonic()
            if remaining <= 0:
                fail()
                return "ERR timeout"
            ready, _, _ = select.select([p.stdout], [], [], remaining)
            if not ready:
                fail()
                return "ERR timeout"
            line = p.stdout.readline()
            if not line:
                state["dead"] = True
                return "ERR no reply"
            try:
                reply = json.loads(line)
            except Exception:
                continue
            if reply.get("id") != rid:
                continue
            if "error" in reply:
                return "ERR " + str(reply["error"])[:200]
            r = reply.get("result") or {}
            content = r.get("content") or []
            text = content[0].get("text", "") if content else ""
            return ("ERR " if r.get("isError") else "") + text

    return p, call


def close(p):
    try:
        p.stdin.close()
        p.wait(timeout=20)
    except Exception:
        p.kill()


def apply(perms):
    r = subprocess.run(
        [sys.executable, os.path.join(HERE, "permission-matrix.py"), "--set-only", ",".join(perms)],
        capture_output=True, text=True,
    )
    if r.returncode != 0:
        raise RuntimeError(
            f"applying permissions failed ({r.returncode}): {r.stdout.strip()[:200]} {r.stderr.strip()[:200]}"
        )


def sign_in(call):
    creds = json.loads(open(CREDS).read())
    r = call("bc_goto", {"path": "https://login.bigcommerce.com/login"}, timeout=60)
    if r.startswith("ERR"):
        raise RuntimeError(f"sign in failed: {r[:120]}")
    time.sleep(2)
    for tool, args in (
        ("bc_type", {"text": "Email", "value": creds["email"]}),
        ("bc_type", {"text": "Password", "value": creds["password"]}),
        ("bc_click", {"text": "commit"}),
    ):
        r = call(tool, args)
        if r.startswith("ERR"):
            raise RuntimeError(f"sign in failed at {tool}: {r[:120]}")
    time.sleep(8)
    status = call("bc_login", {"action": "status"}, timeout=60)
    try:
        signed = not status.startswith("ERR") and json.loads(status).get("signedIn") is True
    except Exception:
        signed = False
    if not signed:
        raise RuntimeError(f"test account is not signed in: {status[:160]}")


def check(r, what):
    if r.startswith("ERR"):
        raise RuntimeError(f"{what}: {r[:160]}")
    return r


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--dry-run", action="store_true")
    args = ap.parse_args()
    stamp = time.strftime("%Y%m%d-%H%M%S")
    name = f"BC Matrix Test {stamp}"
    print("plan:")
    print(f"  1. grant {CREATE_SET}")
    print(f"  2. create a brand named {name!r} as the test account")
    print(f"  3. grant {DELETE_SET}, confirm the brand is listed, delete it")
    print(f"  4. restore the curated set")
    if args.dry_run:
        return 0

    user_p = None
    call_user = None
    changed = False
    restored = False
    restore_failed = False
    created = False
    listed = False
    deleted = False
    gone = False
    try:
        # The harness owns the permission editing; drive it rather than repeat it.
        for perms, label in ((CREATE_SET, "create"), (DELETE_SET, "delete"), (RESTORE_SET, "restore")):
            changed = True
            apply(perms)
            if label == "restore":
                restored = True
            print(f"granted {label}: {', '.join(perms)}", flush=True)
            # Each permission change signs the test account out; start a fresh
            # process and verify a new session or stop.
            if user_p is not None:
                close(user_p)
                user_p = None
            user_p, call_user = mcpserver(USER)
            try:
                sign_in(call_user)
            except RuntimeError as exc:
                raise RuntimeError(f"sign-in after granting {label} failed: {exc}")
            if label == "create":
                check(call_user("bc_goto", {"path": "/manage/products/brands"}), "open brands")
                page = check(call_user("bc_page", {"mode": "elements", "max": 80}), "read brands")
                print("   add control present:", "Add a Brand" in page)
                check(call_user("bc_click", {"text": "Add a Brand…"}), "open brand form")
                call_user("bc_wait", {"text": "Brand", "timeoutMs": 15000})
                check(call_user("bc_type", {"text": "Name", "value": name}), "type brand name")
                saved = check(call_user("bc_click", {"text": "Save"}), "save brand")
                created = True
                print("   create:", saved[:70].replace("\n", " "), flush=True)
            if label == "delete":
                check(call_user("bc_goto", {"path": "/manage/products/brands"}), "open brands")
                page = check(call_user("bc_page", {"mode": "elements", "max": 120}), "read brands")
                listed = name in page
                print("   brand listed after create:", listed, flush=True)
                if listed:
                    found = call_user("bc_find", {"text": stamp})
                    if not found.startswith("ERR") and found.strip() not in ("", '{"hits": []}'):
                        check(call_user("bc_click", {"text": name}), "open brand")
                        call_user("bc_wait", {"text": "Delete", "timeoutMs": 8000})
                        d = check(call_user("bc_click", {"text": "Delete"}), "click delete")
                        deleted = True
                        time.sleep(2)
                        # The confirmation lives outside the DOM; press OK by viewport fraction.
                        check(call_user("bc_click_at", {
                            "x": int(1440 * OK_AT[0]), "y": int(900 * OK_AT[1]),
                        }), "confirm delete")
                        time.sleep(3)
                        print("   delete:", d[:70].replace("\n", " "), flush=True)
                check(call_user("bc_goto", {"path": "/manage/products/brands"}), "open brands after delete")
                after = check(call_user("bc_page", {"mode": "elements", "max": 120}), "read brands after delete")
                gone = name not in after
                print("   brand gone after delete:", gone, flush=True)
            close(user_p)
            user_p = None
            call_user = None
    except Exception as exc:
        print(f"write validation failed: {exc}", flush=True)
    finally:
        if user_p is not None:
            close(user_p)
        if changed and not restored:
            try:
                apply(RESTORE_SET)
                print("curated set restored", flush=True)
            except Exception as exc:
                restore_failed = True
                print(f"restoring the curated permission set failed: {exc}", file=sys.stderr, flush=True)

    if restore_failed:
        return 1
    return 0 if (created and listed and deleted and gone) else 1


if __name__ == "__main__":
    raise SystemExit(main())
