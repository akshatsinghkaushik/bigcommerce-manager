#!/usr/bin/env python3
"""Record a run on the store as a GIF for a changelog entry.

    python3 scripts/record-operation.py <name> <calls.json> [--dry]

The calls file is a JSON list of `[tool name, arguments]`. The calls go to one
manager process, the way the desktop app sends them, so what one call types is
still on the page for the next. The run is recorded with the manager's own
screencast, built into a video, and cut into `docs/media/changelog/<name>.gif`.

`--dry` runs the calls and prints each action's number without recording, for
working out the numbers a `bc_revert` call needs.

Only record what is safe on the store: reading, typing into a filter, moving
between pages, putting a value back. Nothing here saves, sends, charges or
deletes, and the script does not check, so the calls file has to be right.
"""

from __future__ import annotations

import json
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BINARY = ROOT / "target" / "release" / "bigcommerce-manager"
OUT = ROOT / "docs" / "media" / "changelog"


class Manager:
    def __init__(self, record: bool) -> None:
        env = {"BC_RECORD": "1" if record else "0", "BC_SESSION_LABEL": "changelog"}
        import os

        self.env = dict(os.environ, **env)
        self.process = subprocess.Popen(
            [str(BINARY)],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
            env=self.env,
            text=True,
        )
        self.rpc("initialize", {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "changelog", "version": "1"}})
        self.send({"jsonrpc": "2.0", "method": "notifications/initialized", "params": {}})

    def send(self, message: dict) -> None:
        assert self.process.stdin is not None
        self.process.stdin.write(json.dumps(message) + "\n")
        self.process.stdin.flush()

    def rpc(self, method: str, params: dict) -> dict:
        self.send({"jsonrpc": "2.0", "id": 1, "method": method, "params": params})
        assert self.process.stdout is not None
        while True:
            line = self.process.stdout.readline()
            if not line:
                raise SystemExit("the manager exited")
            reply = json.loads(line)
            if reply.get("id") == 1:
                if "error" in reply:
                    raise SystemExit(f"the manager returned an error: {json.dumps(reply['error'])[:200]}")
                return reply.get("result") or {}

    def call(self, name: str, args: dict) -> tuple[bool, str]:
        result = self.rpc("tools/call", {"name": name, "arguments": args})
        content = result.get("content") or [{}]
        text = content[0].get("text", "") if content else ""
        return not result.get("isError", False), text

    def close(self) -> None:
        if self.process.stdin:
            self.process.stdin.close()
        self.process.wait(timeout=30)


def to_gif(video: Path, target: Path, start: float) -> None:
    target.parent.mkdir(parents=True, exist_ok=True)
    ffmpeg = shutil.which("ffmpeg")
    if not ffmpeg:
        raise SystemExit("ffmpeg is needed to build the GIF")
    filters = "fps=4,scale=640:-1:flags=lanczos,split[a][b];[a]palettegen=max_colors=64[p];[b][p]paletteuse=dither=bayer:bayer_scale=3"
    subprocess.run(
        [ffmpeg, "-y", "-v", "error", "-ss", f"{start:.2f}", "-i", str(video), "-t", "10", "-vf", filters, "-loop", "0", str(target)],
        check=True,
    )
    gifsicle = shutil.which("gifsicle")
    if gifsicle:
        subprocess.run([gifsicle, "-O3", "--lossy=100", "-o", str(target), str(target)], check=False)


def main() -> int:
    args = [arg for arg in sys.argv[1:] if not arg.startswith("--")]
    if len(args) != 2:
        print(__doc__)
        return 2
    name, calls_file = args
    dry = "--dry" in sys.argv
    calls = json.loads(Path(calls_file).read_text())
    manager = Manager(record=not dry)
    started = time.monotonic()
    settled = 0.0
    failed = False
    for tool, arguments in calls:
        ok, text = manager.call(tool, arguments)
        if not ok:
            failed = True
        print(f"{'ok  ' if ok else 'FAIL'} {tool} {json.dumps(arguments)[:90]}: {text.splitlines()[0][:110] if text else ''}")
        # The page keeps painting after a call ends. Waiting lets the recording
        # hold the settled page, which is the part worth showing.
        time.sleep(3)
        settled = settled or time.monotonic() - started
    _, log = manager.call("bc_session", {"action": "log"})
    lines = json.loads(log).get("lines", [])
    for line in lines:
        print(f"  #{line.get('seq')} {line.get('tool')}: {(line.get('summary') or line.get('error') or '')[:90]}")
    if dry:
        manager.close()
        return 1 if failed else 0
    if failed:
        manager.call("bc_session", {"action": "stop"})
        manager.close()
        print("a requested call failed; the run was not turned into a GIF", flush=True)
        return 1
    _, stopped = manager.call("bc_session", {"action": "stop"})
    manager.close()
    folder = json.loads(stopped).get("dir") if stopped.strip().startswith("{") else None
    if not folder:
        print(f"the run did not report a folder: {stopped[:200]}")
        return 1
    video = Path(folder) / "video.mp4"
    target = OUT / f"{name}.gif"
    with tempfile.TemporaryDirectory() as scratch:
        local = Path(scratch) / "video.mp4"
        shutil.copy(video, local)
        to_gif(local, target, settled)
    # Keep the original run until the GIF conversion has succeeded.
    shutil.rmtree(folder)
    print(f"{target.relative_to(ROOT)} {target.stat().st_size // 1024} KB")
    return 0


if __name__ == "__main__":
    sys.exit(main())
