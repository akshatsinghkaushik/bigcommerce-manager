---
name: keeping-docs-current
description: Keep the README, docs, changelog and decision records in step with a change, and run the check that catches a stale doc. Use before finishing any change to code, a tool, a setting, the desktop app or agent instructions, and when asked to fix, finish or wrap up work in this repository.
---

# Keeping the docs current

The docs are part of the change. Do them before you report the work as done.
Do not list them as a follow-up for the user.

## The checklist, in order

Run every row. If a row does not apply, say why in your report.

| Step | Do this | Fails or is missing when |
| --- | --- | --- |
| 1 | Add one line under `[Unreleased]` in `CHANGELOG.md`. One sentence a person understands | a change touches `src/`, `app/src/` or `app/src-tauri/src/` and nothing says so. The pre-commit, CI and pre-push checks refuse it |
| 2 | Update the doc that owns the fact, from the table below | its prose still describes the old behaviour |
| 3 | Update `README.md` when the change alters what the project does, how it is set up, what a person sees, a tool's name or a command | the README still shows the old state |
| 4 | Regenerate anything generated. Never edit it directly: `knowledge/navmap.json` after a crawl, then `cargo build --release`, `docs/features/` after an inventory, the matrix after a permission run | generated output is older than its source |
| 4a | Record the GIF for the change and write the changelog entry, as in `docs/agents/skills/changelog-and-gifs.md` |
| 4b | For a tool, prompt, rule or model change, pass the gate in `docs/agents/skills/validating-operations.md` | a model fails a run |
| 5 | Write a decision record in `docs/decisions/` only when you chose between approaches. Copy the template in its README and add a row to its index | a future reader would ask why it is like this |
| 6 | Run `python3 scripts/check-docs.py` and fix everything it prints | a tool, a command or a link in the docs does not exist |

## How a doc is written

Structure first. A reader should get the answer by scanning.

| Use | For |
| --- | --- |
| a table | options, fields, settings, commands, symptoms |
| a mermaid diagram | a flow, a chain, who calls what |
| a GIF | anything a person sees. Under the heading it illustrates |
| a short bullet or one sentence | a rule that fits nowhere else |

| Limit | |
| --- | --- |
| Paragraphs | three lines at most. Longer becomes a table or diagram |
| Sections | a heading, then the structure. No introduction that restates the heading |
| README | short: what it is, the app and MCP GIFs at the top, install, tables, links. Detail goes in `docs/` |
| History | belongs in `CHANGELOG.md`, not in a doc |

README GIFs: `docs/media/app/app-tour.gif` (`node scripts/record-gifs.mjs tour`
in `app`) and `docs/media/mcp-tour.gif` (`node scripts/record-mcp.mjs`). Record
both again when the window or the tools they show change.

## Where each fact belongs

| Fact | Lives in |
| --- | --- |
| what the project is, how to install it, what the window shows, the tool list | `README.md` |
| how the driver works: frames, refs, input, waiting | `docs/architecture.md` |
| what a tool is called and when it refuses | its description in `src/mcp.rs`, and `docs/agents/skills/driving-the-control-panel.md` for the failure shapes |
| what a page offers, and whether it is supported | `docs/features/` (generated) |
| a step-by-step task an agent can be asked to do | `docs/operations/` |
| what a permission gates | `docs/features/permission-map.md` and the matrix (measured) |
| the desktop app, its models, settings, operations, updates and action trail | `docs/app.md` |
| what a person can do after each change, with a GIF | `CHANGELOG.md`, by the rules in `docs/agents/skills/changelog-and-gifs.md` |
| how a tool is used in a task | `docs/operations/README.md` |
| releases, signing, re-crawling | `docs/maintaining.md` |
| a rule every agent must follow | `AGENTS.md`, mirrored to clients by `scripts/sync-agents.sh` |
| a repeatable workflow | `docs/agents/skills/<name>.md` |
| why a choice was made | `docs/decisions/` |

Pick one owner and link to it from anywhere else. Never describe one fact in two
places.

## What counts as a change to the docs

More than a rename. Update the docs when:

- a button, a setting, a dialog or a pane is added, removed or moves;
- a model, a dependency or a download source is added or replaced;
- an error message changes what it asks the user to do;
- a limit changes: steps in a chat turn, the number of models, a file location;
- a command, a flag or an environment variable is added or removed;
- a test is added that a person should know how to run.

If you had to learn it from the code to make the change, a reader has to be
told it.

## Agent instructions and skills

`AGENTS.md` and `docs/agents/skills/*.md` are the only places to edit. The
per-client paths (`CLAUDE.md`, `GEMINI.md`, `.github/copilot-instructions.md`,
`.cursor/rules/`, `.claude/skills/`, `.opencode/skills/`, `.gemini/skills/`) are
generated by `scripts/sync-agents.sh` and carry a banner saying so. The commit
hook runs it, so a commit cannot ship a stale copy. Adding a skill means adding
one file and committing; the copies follow.

## The check

`scripts/check-docs.py` reads the code and the docs together. It fails when:

- `README.md` lists a tool that `src/mcp.rs` does not define, or leaves one
  out;
- a page tells the reader to run a command that `src/main.rs` does not have;
- a link in `README.md`, `docs/*.md`, `docs/decisions/` or the skills points at
  a file that is not there.

It cannot read meaning. A paragraph that is true in every detail and wrong as a
whole passes it. Read the owner doc for your change as well as running it.

## The hooks

`.githooks/pre-commit` is active only after `scripts/install-hooks.sh` has been
run once in a clone. It regenerates the client files when `AGENTS.md` or this
directory changes, re-stages them, and refuses a commit that touches `src/`,
`app/src/` or `app/src-tauri/src/` without a `CHANGELOG.md` line. CI runs the
same two checks, so a clone without the hook is still covered.

`.githooks/pre-push` runs `scripts/code-review.sh` before every push once
`scripts/install-hooks.sh` has been run: the change checks, the test suites and
a CodeRabbit review of the outgoing changes, as in
`docs/agents/skills/code-review.md`.

## What not to do

- Do not copy generated output into prose. Link to it.
- Do not edit a generated file. The hook will overwrite it and the diff will be
  noise.
- Do not describe a feature in two places. Pick the owner above and link.
- Do not write "docs updated later" or leave a docs item in a follow-up list.
