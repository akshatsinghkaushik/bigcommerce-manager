# Working in this repository

A Rust MCP server (`bigcommerce-manager`) that drives the BigCommerce control
panel in a headless Chrome over CDP, and a Tauri desktop app in `app/` that runs
the server plus a local chat agent.

## Before you finish a change

Run each of these. A change is not finished while one fails or is skipped.

| Step | Command | Fails when |
| --- | --- | --- |
| 1. Tests | `cargo test`, and `(cd app/src-tauri && cargo test)` | a behaviour you changed broke |
| 2. Window test, if the window changed | `(cd app && npx vite build && node --test tests/ui.test.mjs)` | the window no longer does what it says |
| 3. Docs | `python3 scripts/check-docs.py` | a tool, command or link in the docs no longer exists |
| 4. Changelog | a line under `[Unreleased]` in `CHANGELOG.md` | a change touches `src/`, `app/src/` or `app/src-tauri/src/` and nothing says so |
| 5. The doc that owns the topic | find it in `docs/agents/skills/keeping-docs-current.md` | the prose still describes the old behaviour |
| 5a. The changelog entry and its GIF | one entry per change, with a GIF, as in `docs/agents/skills/changelog-and-gifs.md` | a change has no entry, its entry has no explanation, or it shows nothing |
| 5b. Other docs and GIFs made stale | the table in that skill | a doc or a GIF still shows the old behaviour |
| 5c. Operations, if a tool, prompt, rule or model changed | `scripts/eval-models.sh -n 15 all`, as in `docs/agents/skills/validating-operations.md` | any model fails any run, or a tool has no scenario |
| 6. Agent instructions | `sh scripts/sync-agents.sh --check` | `AGENTS.md` or a skill changed and the copies are stale |
| 7. Code review | `sh scripts/code-review.sh` after committing, or `coderabbit review --agent --gate minor --uncommitted --include-untracked` while uncommitted, as in `docs/agents/skills/code-review.md` | any check fails or CodeRabbit finds an issue at minor or above |

Steps 3 to 5 are not a follow-up task and are not left for the user. They are
part of the change. Do them before you report the work as done.

Step 7 runs automatically in `.githooks/pre-push` once
`scripts/install-hooks.sh` has been run. Never push with
`git push --no-verify` or `BCM_SKIP_REVIEW=1` unless the user says so in the
session; fix every finding at minor or above and re-run the gate first.

## Two rules for anything a person uses

- **Do the step for the user.** If the app can perform a step, it performs it:
  a download, an unpack, a move, a restart. A message that asks the user to do
  something is allowed only for a step the app cannot do, such as installing
  Chrome or typing a password. Never tell the user to unpack an archive, move a
  file or run a command that the app could have run.
- **Show what is happening.** Work that takes time reports its progress and its
  log through an operation record (`ops::OpHandle`), and its failure says what
  went wrong.
- **Record what an action replaces.** An action that changes a value on the page
  returns `__undo` from its handler, so `bc_revert` can put it back. A new
  action that changes a value does the same. An action that cannot be put back
  returns none, and the window says why.

## Layout

| Path | What it is |
| --- | --- |
| `src/browser.rs` | Chrome lifecycle, CDP over one websocket, screencast, settle |
| `src/probe.js` | the in-page half: frame walk, refs, element descriptions |
| `src/ops.rs` | the operations (goto, page, click, type, upload, query...) with audit |
| `src/mcp.rs` | the 25 tools and two resources |
| `app/src/audit.js` | the action trail in the window, and putting an action back |
| `app/src-tauri/src/chats.rs` | the chats and which actions belong to each |
| `app/src-tauri/src/guard.rs` | rules that stop a small model getting a task wrong |
| `tests/revert_live.rs` | putting actions back on the signed-in store, over MCP in one process |
| `src/session.rs` | audit.jsonl, screenshots, frames, report.html/md, video.mp4 |
| `src/inventory.rs`, `src/changelog.rs` | the page crawler and the docs changelog watcher |
| `app/src-tauri/src/agent.rs` | the chat loop |
| `app/src-tauri/src/models.rs` | the model catalog, the saved choice and the chat target |
| `app/src-tauri/src/llama.rs` | the model server process and the downloader |
| `app/src-tauri/src/ollama.rs` | Ollama on this computer and Ollama Cloud model lists |
| `app/src-tauri/src/deps.rs` | Chrome, ffmpeg and the llama.cpp server |
| `app/src-tauri/src/update.rs` | release lookup and the in-place update |
| `app/src-tauri/src/ops.rs` | one record per operation: state, progress, log |
| `app/tests/ui.test.mjs` | the window in a browser, on fixed data |
| `docs/` | everything a person reads; `docs/agents/skills/` is for agents |
| `docs/decisions/` | why a choice was made, one record each |
| `scripts/check-docs.py` | checks that the docs agree with the code |
| `scripts/record-operation.py` | records a run on the store as a GIF for a changelog entry |
| `app/scripts/record-gifs.mjs` | records the window as a GIF per changelog entry |
| `scripts/sync-agents.sh` | generates every client's instructions and skill copies |
| `scripts/code-review.sh` | the pre-push review gate: checks, tests and CodeRabbit |

## Build and test

The code needs Rust 1.92 or newer: the manager uses let chains and the locked
Tauri dependencies in `app/src-tauri/Cargo.lock` require 1.92.

```bash
cargo build --release            # manager; re-run after editing knowledge/
cargo test                       # unit tests, no browser
node --test tests/probe.test.mjs # in-page classifiers, no browser
(cd app && npm install)
(cd app/src-tauri && cargo test)    # the app's logic, no browser
(cd app && npx vite build && node --test tests/ui.test.mjs)
(cd app && npm run tauri build -- --bundles app)
```

`node scripts/stage-manager.mjs` (run from `app`) must run before the app
builds: it copies the manager binary where the bundle expects it.

Live suites drive a real signed-in store. They need `BC_E2E=1`, `llama-server`
on 8081 with a model, and the Chrome profile signed in. Run them one at a time:
every test drives the same Chrome.

```bash
cd app/src-tauri
BC_E2E=1 cargo test --release --test features   -- --test-threads=1  # every tool
BC_E2E=1 cargo test --release --test agent_loop -- --test-threads=1  # model turns
```

A sequence of separate command line calls does not keep what was typed on the
page. A live test that needs state from an earlier call speaks MCP to one
process: see `tests/revert_live.rs`.

## Rules worth not relearning

### The driver

- Every control panel section renders in a same-origin `#content-iframe`.
  No selector reaches it from the top document; the probe walks the frame tree.
- **A ref is a position, not an identity.** `bc_page` pins refs to the page by
  its frame URLs plus element count and text length. Any navigation or in-place
  re-render makes them fail with `stale_ref`, and refs saved by a previous run
  are refused. Always `bc_page` again after something changes.
- **Type by label, not by guess.** `bc_type` focuses the element in-page and
  refuses anything `typeable()` rejects (buttons, links, selects, disabled,
  read-only, date pickers). The refusal names the label to use instead.
- `bc_page` prints a `text fields:` line before the element list. That line,
  not prompt wording, is what lets a small model find a filter among 200 links.
- A role name passed as a selector (`"textbox"`) resolves only when exactly one
  element in the whole frame tree has that role; otherwise the error lists the
  candidates by label.
- The chat loop refuses a repeat of a call that just failed, except `bc_page`,
  and forgets the refusal after any success.
- A dialog in a closed shadow root is invisible to the DOM and to refs. Read its
  button position from a screenshot and use `bc_click_at`.
- A blank `#content-iframe` looks ready. `sig()` reports `pending` and `settle()`
  wants three quiet samples; do not shorten that.
- Ack screencast frames by writing to the socket directly. Going through the
  reply read loop swallows the caller's reply and every call times out.
- ffmpeg 9 removed `-vsync`; the video build uses `-fps_mode vfr`.
- Applying permissions signs the test account out. Order: apply, sign in, act.

### The app

- **The manager is one binary.** The app copies the manager out of its bundle
  into the data directory on every start, when the two differ, and starts only
  that copy. The app never starts a manager from `PATH`.
- **The manager reads its own config.** The app does not pass `BC_STORE_URL`.
  Saving a store means calling `bc_config`, then restarting the manager.
- **The mock must answer what the real command answers.** A mock that
  returned a field the manager never sends hid a header that was always wrong.
  Check the handler's real output before writing its mock.
- **A desktop session has a short `PATH`.** Use `deps::search_path()` when
  looking for a tool and when starting a child process. It adds the Homebrew
  folders on macOS.
- **Operations are found by reading a file, not by events.** Every change is
  appended to `operations.jsonl`, and the window polls it. Nothing is pushed.
  Operation numbers are unique across launches.
- **An error from an install is an instruction.** `deps::install` returns
  `Err` only when the user has to do the next step, and the text is what they
  need. Anything the app can do, it does before that.
- **llama.cpp releases are one per build number.** Tag `b<number>`, archive
  `llama-b<number>-bin-<platform>.tar.gz` or `.zip`. The release the API calls
  latest may hold no binaries, so `pick_server_asset` walks the newest builds.
  There is no Intel Mac build.
- **An update is installed only when it is newer.** `update_install` refuses
  otherwise, so a restart during an update cannot install the same version
  again in a loop.
- **One logo, one palette.** `app/public/logo.svg` is the only logo file to edit.
  Run `node scripts/make-icons.mjs` after it changes. The window takes colours
  from the tokens in `app/src/style.css`, and the report has the same values in
  `src/session.rs`. Change both together. Everything is dark.
- **The window title bar has no buttons.** It is the drag region. Actions
  belong in a pane or in Settings.
- **Active is blue-violet, inactive is grey, failed is red.** Use `--accent`,
  `--idle` and `--bad`.
- **Actions belong to a chat.** `chats.json` keeps run and number. A revert from
  the window goes through `chat_revert`, so it is counted for the chat.
- **State goes in the status bar** at the bottom, as plain text: no pills,
  borders or buttons.
- **A value action records what it replaced.** The handler puts `__undo` in its
  result and `trace` writes it to the audit line as `undo`. Kinds: `text`,
  `checked`, `checked_many`, `selected`, `location`.
- **A revert is an action.** It records `reverts` and its own `undo`, so it can
  be reverted in turn. `Session::chain_head` follows the chain. Only the newest
  action in a chain may be reverted.
- **A revert finds a field by its visible name**, never by a ref. A ref is a
  position and has expired by then.
- **A put back may reopen a page.** When the action happened on another page,
  `return_to` goes there first, which drops unsaved entries on the current
  page. The result says so with `reopened`.
- **Run files are served to the window over `bcm://`.** The protocol handler in
  `main.rs` serves only files inside the newest run folder, with Range support
  for video. The Report, Video, Run log and Assets panels read everything from
  there; nothing opens an external app except the explicit open-folder buttons.
- **The turn is read, not pushed.** `agent::Turn` holds the running flag, the
  thinking flag and the calls. `turn_state` returns it. `agent_cancel` sets a
  flag that `run_turn` reads before its next action.
- **A rule in code, not in the prompt.** When a model gets a task wrong, fix it
  in `guard.rs` or the chat loop: fill the missing argument, refuse the call,
  do the read.
- **`checked` is sent only when it is set.** The in-page code reads an absent
  `checked` as switch to the other state. `null` would mean set to false.

## The model

The chat runs on one of three providers. llama.cpp serves a GGUF file from
`CATALOG` in `app/src-tauri/src/models.rs`, which the app starts and downloads.
Ollama on this computer is listed from its local `/api/tags` and needs no
download. Ollama Cloud is listed from `https://ollama.com/v1` with an API key
saved in `settings.json` (or `OLLAMA_API_KEY`). The chosen model is saved as its
id there: a catalog id, `ollama-local:<name>` or `ollama-cloud:<name>`. The
provider prefix is the whole difference; `ChatTarget` in `models.rs` turns it
into the URL, the model name and the key.

An Ollama model that reports `tools` false is shown but cannot be chosen: the
agent cannot run without tool calls. `OLLAMA_HOST` and `OLLAMA_CLOUD_URL` move
the two Ollama endpoints. The cloud key is written mode 600 and never sent back
to the window.

The default is Qwen2.5 7B Instruct Q4_K_M (`models/model.gguf`, the file name
from before the catalog existed). Every model on offer passes every scenario 15
times. A model that cannot is removed, not labelled. Keep every catalog model's
file on the development machine.

The server runs with `--jinja` and a 16k context, because a page read plus
twenty-five tool schemas does not fit in 8k. The 3B Qwen was tried and removed:
it repeated failing calls and narrated work it had not done. Reasoning for that
is in `docs/decisions/0001-local-model-is-7b.md`, and the catalog is described in
`docs/app.md`.

## Releasing

Releases are cut by hand: pushing to `main` does not create one, because
`.github/workflows/release.yml` runs only for a `v*` tag (or manual dispatch).
Bumping versions means four files: `Cargo.toml`, `app/src-tauri/Cargo.toml`,
`app/src-tauri/tauri.conf.json`, `app/package.json`. Then tag `v<version>` and
push the tag.

- CI builds Linux (deb, AppImage) and Windows (msi, nsis) and attaches them.
- macOS is built here: `app/scripts/build-macos.sh` produces a universal app,
  which requires both manager slices (`cargo build --release --target
  aarch64-apple-darwin` and `x86_64-apple-darwin`) because the staging script
  lipo-joins them. Upload the zip and dmg to the same release. The macOS update
  installs the zip, so every macOS release needs one.
- After publishing, `gh workflow run windows-smoke -f tag=v<version>` installs
  the release on a Windows runner and fails if the app exits within 20 seconds.
- Signing is wired but off: Windows CI reads `WINDOWS_CERT_PFX` and
  `WINDOWS_CERT_PASSWORD`; the macOS script signs and notarizes when the
  keychain and `APPLE_ID`/`APPLE_PASSWORD`/`APPLE_TEAM_ID` is present.
  Details in `docs/maintaining.md`.

## Security

- No credentials in the repository, ever. The test store's passwords live only
  in mode-600 files outside the repo. A password that appears in a chat or is
  echoed into a transcript is exposed: rotate it, do not reuse it.
- The manager never signs in on its own; a human signs in once in the profile
  window it opens. It drives its own Chrome profile, not the user's browser.
- Every call is audited, failures included. Publishing, deleting, charging or
  emailing is confirmed with the user first; the system prompt enforces it.
- An app update is not checked against a signature. It comes over HTTPS from
  this repository's release and from nowhere else. Do not add another source.

## Docs are part of the change

A behaviour change is not finished until its docs move with it. The checklist is
the table at the top of this file. The owner of each fact is in
`docs/agents/skills/keeping-docs-current.md`. The short version:

1. a line under `[Unreleased]` in `CHANGELOG.md` (the pre-commit hook refuses a
   commit that touches `src/`, `app/src/` or `app/src-tauri/src/` without it);
2. the doc that owns the topic, from the map in that skill;
3. `README.md` when the change alters what the project does, how it is set up,
   or what a person sees;
4. regenerate anything generated (`knowledge/`, `docs/features/`, the matrix),
   never edited directly;
5. an ADR in `docs/decisions/` only when you chose between approaches;
6. `python3 scripts/check-docs.py`, then fix what it reports;
7. one changelog entry per change, with its explanation and its GIF, as in
   `docs/agents/skills/changelog-and-gifs.md`.

Agent instructions have one source: `AGENTS.md` and `docs/agents/skills/*.md`.
`scripts/sync-agents.sh` writes the per-client files and the hook re-runs it, so
the copies cannot drift; edit the source, not a generated file. Both hooks
(`pre-commit` and `pre-push`) are active only after `scripts/install-hooks.sh`
has been run, so run the `--check` yourself when you have not.

## Where knowledge belongs

- A fact about how a page behaves: `docs/architecture.md` or a skill in
  `docs/agents/skills/`.
- A repeatable workflow: a skill, not a paragraph in the README.
- What a page offers or what a permission gates: generated, never typed out directly.
  See `docs/agents/skills/permission-matrix.md`.
- What the desktop app does: `docs/app.md`.
