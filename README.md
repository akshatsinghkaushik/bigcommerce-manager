# bigcommerce-manager

A desktop app and an MCP server that drive the BigCommerce control panel in a
Chrome they own, and leave a step by step record of everything they did.

You point it at your store and sign in once. From there you can chat to an agent
inside the app, or let any agent that speaks MCP run control panel work through
the server. Every action is audited, screenshotted and recorded, so a run can be
reviewed afterwards instead of taken on trust.

## Desktop app

The app is the shortest path. Download the build for your system from the
[releases page](https://github.com/akshatsinghkaushik/bigcommerce-manager/releases):

| System | File |
| --- | --- |
| macOS (Intel and Apple Silicon) | `BigCommerce-Manager-<version>-universal-macos.app.zip`, or the `.dmg` |
| Windows | `BigCommerce.Manager_<version>_x64-setup.exe`, or the `.msi` |
| Linux | `BigCommerce.Manager_<version>_amd64.AppImage`, or the `.deb` |

The builds are not signed. macOS and Windows show a warning the first time you
open one.

On first run, open Settings (top of the chat pane) and do three things:

1. **Store.** Save your store address, then choose Open sign-in window. Sign in
   to the control panel in the window that opens and choose Check sign-in.
2. **Model.** Pick the model the chat runs on. The app downloads it. The default
   is Qwen2.5 7B Instruct. Each model's row says how it did in the app's chat
   tests. Qwen3.5 4B, Ministral 3 3B and Qwen3.5 9B passed all four turns.
3. **Dependencies.** The app checks for Chrome, ffmpeg and the llama.cpp server
   and installs what it can. Chrome is the one you install yourself.

The window has three parts:

- **The status bar** at the bottom shows the store, whether the agent is signed
  in, and the model in use.
- **Chats** lists your chats. Each keeps its own messages and actions. Start one
  with the plus button beside the chat title or in the list.
- **Actions** lists every call the agent made in the current chat, with failures
  marked. Each entry opens to show its arguments and result, and says whether it
  can be put back.
- **Notifications**, beside Settings, drops down what the app did on its own:
  downloads, installs, model starts and updates, each with its progress and log.
  Finished ones can be dismissed.
- **Chat** is where you ask for something. The agent shows each action it takes,
  and **Live browser** mirrors the page it is working on.

Settings also has **Updates**. On macOS it downloads the newest release, swaps
the app where it is and restarts it, so nothing is installed a second time. On
Windows and Linux it opens the release page.

### What the agent is doing, and stopping it

When you send a message, the chat shows each action as the agent takes it: a
line for each call, marked done or failed, with the time it took. A line that
says the agent is waiting means the model is choosing its next step. The time
since the message appears under the list.

While a turn runs, the Send button becomes Stop. It stops the agent after the
action it is on now, and the actions that ran stay in the Actions tab.

### Putting an action back

Not every action can be put back. These can:

- text typed into a field;
- a checkbox or radio that was set, or a group of them;
- a select choice;
- a move to another page.

Open the action under Actions and choose Revert. A revert is an action of its
own, so it can be reverted in turn, which applies the original again. Each
action shows whether it is in place or put back, and lists every put back and
re-application with its time.

A click, a key press or a file upload cannot be put back, because it may have
saved, sent or deleted something. Reading a page changed nothing, so there is
nothing to put back. The action's entry says which case applies.

A revert changes what is on the page. It does not undo a change that was
already saved. If the action was on another page, the app asks before it
reopens that page, because anything typed on the current page that was not
saved is lost when it does.

An agent connected to the server can do the same with `bc_revert`.

The app runs the chat on your machine. No request leaves it, and no API key is
needed.

## Server only

Any agent that speaks MCP can use the server without the app.

**macOS or Linux**

```bash
git clone https://github.com/akshatsinghkaushik/bigcommerce-manager
cd bigcommerce-manager
./scripts/install.sh
```

**Windows** (PowerShell)

```powershell
git clone https://github.com/akshatsinghkaushik/bigcommerce-manager
cd bigcommerce-manager
powershell -ExecutionPolicy Bypass -File scripts/install.ps1
```

The installer builds the server, puts the binary on your PATH, checks Chrome and
installs ffmpeg if it is missing. When it finishes you should see:

```
chrome   ok      /Applications/Google Chrome.app/Contents/MacOS/Google Chrome
ffmpeg   ok      /opt/homebrew/bin/ffmpeg
```

Then, two commands:

```bash
bigcommerce-manager config --store https://store-abc.mybigcommerce.com
bigcommerce-manager login open
```

A Chrome window opens at your store. Sign in, then run:

```bash
bigcommerce-manager login done
```

It should answer `"signedIn": true`. That is the whole setup. The profile keeps
the session, so you never sign in again.

### Connect your agent

Add this to your agent's MCP config, with the path the installer printed:

```json
{
  "mcpServers": {
    "bigcommerce-admin": {
      "command": "/Users/you/.local/bin/bigcommerce-manager"
    }
  }
}
```

That shape works for Claude Code, Cursor and OpenCode. Start a new session and
ask for `bc_status`. It answers with the store, the browser and the current page.

## What a run leaves behind

Each run writes to `~/.local/share/bigcommerce-manager/sessions/<run>/`:

| File | For |
| --- | --- |
| `report.html` | you: a timeline with the steps, the pages and a screenshot per change |
| `report.md` | your agent: the same run as compact markdown plus the full record as JSON |
| `video.mp4` | the run as a screen recording, each frame held for its real duration |
| `audit.jsonl` | the raw record, one line per action |
| `steps/` | the screenshots |

Both reports and the video are built automatically when the run stops. Ask the
agent for `bc_session` with `{"action": "stop"}`, or run
`bigcommerce-manager session stop`. It returns the paths. In the app, the links
sit under the live view once a run has finished.

## Tools

| Tool | Use |
| --- | --- |
| `bc_status` | where am I, browser, run |
| `bc_login` | sign the profile in once, check it, restart the browser |
| `bc_open`, `bc_goto` | go to a control panel path |
| `bc_page` | read the screen as numbered elements plus text |
| `bc_click`, `bc_click_at` | act on an element, or on a point when a dialog gives no element |
| `bc_type`, `bc_select`, `bc_key`, `bc_scroll` | act on it |
| `bc_check`, `bc_check_many` | set one checkbox, or several at once |
| `bc_upload` | attach a local file to a file input |
| `bc_wait` | wait for a selector, text or URL instead of sleeping |
| `bc_query` | read a table or list as structured rows |
| `bc_next_page` | turn a paginated list forward or back |
| `bc_find`, `bc_read` | locate text, read the page |
| `bc_screenshot` | save the current page into the run |
| `bc_session` | status, log, stop (builds the reports and the video) |
| `bc_nav` | the control panel map: sections, routes, what is on each page |
| `bc_access` | what a staff role can reach and change |
| `bc_config` | show or set the store |
| `bc_revert` | put back what an earlier action of this run replaced |

The control panel renders every section inside a same-origin iframe, which no
selector engine reaches from the top document. The server walks the whole frame
tree, resolves the target, then dispatches real input at its on-screen position
over the DevTools protocol.

## If something goes wrong

| Symptom | Cause | Fix |
| --- | --- | --- |
| The app says no store is configured | the store address is not saved | Settings, Store, save the address, then sign in |
| The chat says the model server is not answering | no model is loaded | Settings, Model, choose Load model. Progress is under Notifications |
| `Model state: not downloaded` | the model file is missing or incomplete | Settings, Model, choose Download on its row |
| A download stops part way | the connection dropped or the app closed | choose Download again. It starts over and the old partial file is replaced |
| Chrome is missing | Chrome or Chromium is not installed | install Chrome, or set `BC_CHROME` to the binary |
| `chrome   missing` from `setup` | same, for the server | same |
| `"signedIn": false` after `login done` | the sign-in did not finish, or the store signed out | run `login open` again and finish signing in |
| `browser_launch: Chrome did not open a debugging port` | a previous browser still owns the profile | `bigcommerce-manager login restart` |
| `video.mp4` is missing | ffmpeg not found | Settings, Dependencies, install ffmpeg. Or run `bigcommerce-manager setup` |
| The update says it could not write to the folder | the app sits where your user cannot write | move the app to Applications and check again |
| The model server cannot be installed on an Intel Mac | llama.cpp publishes no Intel Mac build | install llama.cpp yourself. The app uses a `llama-server` on `PATH` |
| `not_revertible` from `bc_revert` | the action changed nothing that can be put back | undo it on the page |
| `not_the_newest` from `bc_revert` | the action was already put back, or applied again | revert the action it names |
| `stale_ref` from `bc_click` | the page changed since the last read | call `bc_page` again, then act |
| `not_found` for a visible element | the element is inside a cross-origin frame | out of scope. See Limits |

## Configuration

`~/.config/bigcommerce-manager/config.json` holds `storeUrl`, `profile`,
`headless` and `keepFrames`. Environment overrides:

| Variable | Effect |
| --- | --- |
| `BC_STORE_URL` | the store to drive |
| `BC_PROFILE` | a different Chrome profile directory |
| `BC_HEADLESS=0` | run with a visible window |
| `BC_CHROME` | path to Chrome or Chromium |
| `BC_FFMPEG` | path to ffmpeg |
| `BC_RECORD=0` | no screencast, no video |
| `BC_KEEP_FRAMES=1` | keep the raw frames after the video is built |
| `BC_TRACE=1` | log each DevTools call with its duration to stderr |

The app keeps its own files in the platform's application data folder, under
`bigcommerce-manager/`: the manager binary, the models, the llama.cpp server, the
chosen model in `settings.json` and the operation log `operations.jsonl`.

## Control panel map

`bc_nav` serves a map of the control panel crawled from the live side
navigation, plus one level down for sections that hide their pages behind a
landing page. To refresh it against your own store:

```bash
bigcommerce-manager crawl   # needs the signed-in profile
cargo build --release            # the map is embedded in the binary
```

`bc_access` serves `knowledge/access-control.md`, the role and permission
reference, written from public documentation and from what the UI shows for an
account.

## Documentation

- [docs/app.md](docs/app.md): the desktop app, its models, settings, updates and
  tests
- [docs/features/](docs/features/README.md): every control panel page, what it
  offers, and whether the driver can act on it today
- [docs/operations/](docs/operations/README.md): task recipes with the exact
  tool calls
- [docs/architecture.md](docs/architecture.md): browser, frames, input, waiting
- [docs/audit-and-reports.md](docs/audit-and-reports.md): the audit line, both
  reports, the network map, the video
- [docs/maintaining.md](docs/maintaining.md): refreshing the map, the inventory
  and the changelog
- [AGENTS.md](AGENTS.md): how to build, test and release here, and the rules an
  agent working in this repository follows
- [docs/agents/skills/](docs/agents/skills/): the permission matrix, driving the
  control panel, debugging a chat turn, keeping the docs current
- [docs/decisions/](docs/decisions/README.md): why the larger choices were made

## Safety

- The tool cannot sign in. You sign in once, in a window it opens.
- It drives its own Chrome profile, not your everyday browser, and closes the
  browser when the server exits.
- Reads and navigation are free. Publishing, deleting, charging or emailing is
  the caller's decision; the server tells the agent to confirm with you first.
- Every call is audited, including the ones that failed.

## Limits

- The driver works as an admin level user on the control panel. Vendor and
  customer surfaces are out of scope for now.
- Cross-origin iframes are not reached, so storefront preview and embedded app
  frames are off limits.
- The map covers the side navigation, not links that only exist inside a page.
- App updates come over HTTPS from this repository's releases. The app is not
  signed, so an update is not checked against a signature.
- Each model has been run through the app's chat tests once. The results are in
  [docs/app.md](docs/app.md).

## Development

You need Rust 1.88 or newer, Node 22 and Chrome for the window tests.

```bash
cargo build --release            # the manager
cargo test                       # manager unit tests, no browser
node --test tests/probe.test.mjs  # in-page classifiers, no browser

cd app
npm install
npm run tauri dev                 # the window against the manager built above

cd src-tauri && cargo test       # the app's logic: models, updates, operations
cd .. && node --test tests/ui.test.mjs  # the window in a browser, on fixed data

cd .. && python3 scripts/check-docs.py  # the docs still agree with the code
```

In the repository root, with `BC_E2E=1`: `cargo test --release --test revert_live`
puts actions back on the store.

The window test builds nothing. Run `npx vite build` in `app` first if you
changed the window's files.

Live suites drive a real signed-in store. They need `BC_E2E=1`, `llama-server`
on 8081 with a model, and the Chrome profile signed in. Run them one at a time:
every test drives the same Chrome.

```bash
cd app/src-tauri
BC_E2E=1 cargo test --release --test features   -- --test-threads=1  # every tool
BC_E2E=1 cargo test --release --test agent_loop -- --test-threads=1  # model turns
```

```bash
cargo test --release --test revert_live -- --test-threads=1  # puts actions back on the store
```

Run `scripts/install-hooks.sh` once after cloning. It turns on the commit hook
that keeps the agent instructions in sync and refuses a change with no
changelog line.

## Disclaimer

This tool was developed by AI, with strictly no access to any BigCommerce or
Commerce codebase.

The author is an employee of BigCommerce Platform and the Commerce company, and
does have access to internal codebases, but none of that knowledge is applied
directly in building this tool. Everything here is based on public API
documentation and support articles for the APIs and features used, and on direct
experimentation: calling the platform, observing how it behaves, and having AI
agents build on those observations rather than on internal references.

It is developed by that employee in a personal capacity, with the insight into
how these tools and systems are meant to work. It is not an official
BigCommerce product, is not endorsed by BigCommerce, and is not supported by
BigCommerce support.

Use it on stores you are authorised to operate. The audit log exists so that
every change an agent makes can be reviewed afterwards.

## License

GNU General Public License v3.0 or later. See `LICENSE`.
