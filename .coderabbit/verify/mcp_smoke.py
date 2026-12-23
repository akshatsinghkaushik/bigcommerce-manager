#!/usr/bin/env python3
"""Smoke-test the bigcommerce-manager MCP server over stdio.

    python3 -I .coderabbit/verify/mcp_smoke.py [path/to/bigcommerce-manager]

Starts no browser and needs no store: initialize, tools/list (25 tools) and a
knowledge-only bc_nav call. Exits 1 on any mismatch.
"""
from __future__ import annotations

import json
import pathlib
import queue
import subprocess
import sys
import threading
import time

ROOT = pathlib.Path(__file__).resolve().parents[2]
BINARY = pathlib.Path(sys.argv[1]) if len(sys.argv) > 1 else ROOT / "target" / "release" / "bigcommerce-manager"

MESSAGES = [
    {"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "verify", "version": "1"}}},
    {"jsonrpc": "2.0", "method": "notifications/initialized"},
    {"jsonrpc": "2.0", "id": 2, "method": "tools/list"},
    {"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {"name": "bc_nav", "arguments": {"query": "products"}}},
]


def main() -> int:
    if not BINARY.exists():
        print(f"missing {BINARY}; run: cargo build --release", file=sys.stderr)
        return 1
    process = subprocess.Popen(
        [str(BINARY)],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
    )
    try:
        assert process.stdin is not None and process.stdout is not None
        process.stdin.write("\n".join(json.dumps(message) for message in MESSAGES) + "\n")
        process.stdin.flush()
        # A reader thread drains buffered lines; select() would wait on an empty
        # OS pipe while Python already holds the next reply.
        lines: queue.Queue[str | None] = queue.Queue()

        def pump() -> None:
            assert process.stdout is not None
            for line in process.stdout:
                lines.put(line)
            lines.put(None)

        threading.Thread(target=pump, daemon=True).start()
        replies = {}
        deadline = time.monotonic() + 30
        while len(replies) < 3:
            remaining = deadline - time.monotonic()
            if remaining <= 0:
                print("timed out waiting for MCP replies", file=sys.stderr)
                return 1
            try:
                line = lines.get(timeout=remaining)
            except queue.Empty:
                print("timed out waiting for MCP replies", file=sys.stderr)
                return 1
            if line is None:
                break
            reply = json.loads(line)
            if "id" in reply:
                replies[reply["id"]] = reply
        name = replies[1]["result"]["serverInfo"]["name"]
        tools = replies[2]["result"]["tools"]
        nav = replies[3]["result"]["content"][0]["text"]
        assert name == "bigcommerce-manager", name
        assert len(tools) == 25, f"expected 25 tools, got {len(tools)}"
        for wanted in ("bc_goto", "bc_page", "bc_revert", "bc_session", "bc_nav"):
            assert any(tool["name"] == wanted for tool in tools), f"missing tool {wanted}"
        assert "Products" in nav, nav[:200]
        print(f"MCP smoke passed: {name}, {len(tools)} tools, bc_nav answers")
        return 0
    finally:
        process.kill()
        process.wait(timeout=10)


if __name__ == "__main__":
    raise SystemExit(main())
