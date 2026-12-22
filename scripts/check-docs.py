#!/usr/bin/env python3
"""Check that the documentation agrees with the code.

The docs go stale in ways a reader cannot spot: a tool is renamed and the
README keeps the old name, a command is removed and a page still tells someone
to run it, a file moves and a link dies. This finds those, so a change that
forgets its docs fails here instead of in front of a reader.

    python3 scripts/check-docs.py

It is run by the pre-commit hook and by CI. Exit code 1 lists every mismatch.
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PROSE = [
    ROOT / "README.md",
    *sorted((ROOT / "docs").glob("*.md")),
    *sorted((ROOT / "docs" / "decisions").glob("*.md")),
    *sorted((ROOT / "docs" / "agents" / "skills").glob("*.md")),
]


def tools_in_code() -> set[str]:
    source = (ROOT / "src" / "mcp.rs").read_text()
    return set(re.findall(r'"name": "(bc_[a-z_]+)"', source))


def tools_in_readme() -> set[str]:
    readme = (ROOT / "README.md").read_text()
    section = readme[readme.index("## Tools"):readme.index("## If something goes wrong")]
    return set(re.findall(r"`(bc_[a-z_]+)`", section))


def cli_commands_in_code() -> set[str]:
    source = (ROOT / "src" / "main.rs").read_text()
    return set(re.findall(r'^\s+"([a-z]+)" =>', source, flags=re.M))


def cli_commands_in_prose() -> list[tuple[Path, str]]:
    found = []
    for path in PROSE:
        for command in re.findall(r"bigcommerce-manager ([a-z]+)", path.read_text()):
            if command not in {"config", "setup"}:
                found.append((path, command))
    return found


def broken_links() -> list[str]:
    broken = []
    for path in PROSE:
        text = re.sub(r"```.*?```", "", path.read_text(), flags=re.S)
        for target in re.findall(r"\]\(([^)\s]+)\)", text):
            if target.startswith(("http://", "https://", "mailto:", "#")) or "<" in target:
                continue
            resolved = path.parent / target.split("#")[0]
            if not resolved.exists():
                broken.append(f"{path.relative_to(ROOT)} links to {target}, which does not exist")
    return broken


def missing_tours() -> list[str]:
    head = "\n".join((ROOT / "README.md").read_text().splitlines()[:30])
    wanted = ["docs/media/app/app-tour.gif", "docs/media/mcp-tour.gif"]
    return [f"README.md does not show {gif} near the top" for gif in wanted if gif not in head]


def main() -> int:
    problems: list[str] = []

    code_tools = tools_in_code()
    readme_tools = tools_in_readme()
    for name in sorted(code_tools - readme_tools):
        problems.append(f"README.md does not list the tool {name}")
    for name in sorted(readme_tools - code_tools):
        problems.append(f"README.md lists {name}, which src/mcp.rs does not define")

    commands = cli_commands_in_code()
    for path, command in cli_commands_in_prose():
        if command not in commands:
            problems.append(f"{path.relative_to(ROOT)} tells the reader to run `{command}`, which src/main.rs does not have")

    problems.extend(broken_links())
    problems.extend(missing_tours())

    for problem in problems:
        print(f"check-docs: {problem}")
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
