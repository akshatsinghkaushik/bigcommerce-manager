# The desktop app

A Tauri window over the same manager binary the CLI and every harness use. It
adds a face, not a second implementation: the manager is started as a child
process and spoken to over MCP, so refs, auditing and reports behave exactly as
they do from a terminal.

```
app/
  index.html, src/           the window: activity, chat, live view, settings
  tests/ui.test.mjs          the window in a browser, on fixed data
  src/audit.js                 the action trail: what each action did, and putting it back
  src-tauri/src/mcp.rs       MCP client for the manager process
  src-tauri/src/live.rs      newest screencast frame and the audit tail
  src-tauri/src/agent.rs      the chat loop: model, tools, results, repeat
  src-tauri/src/models.rs    the model catalog and the saved choice
  src-tauri/src/llama.rs     the model server process and the downloader
  src-tauri/src/deps.rs      Chrome, ffmpeg and the llama.cpp server
  src-tauri/src/update.rs    release lookup and the in-place update
  src-tauri/src/ops.rs       one record per operation, with progress and log
```

## Running it

```bash
cd app
npm install
npm run tauri dev      # or: npm run tauri build
```

![The app: actions, chat, live browser](../docs/media/app/app-tour.gif)

The window has a title bar, three panes and a status bar. The title bar holds
the logo and the app name, holds no buttons, and dragging it moves the window.
The status bar at the bottom shows, as plain text, the store, the connection
state and the model in use.

| Pane | What it is |
| --- | --- |
| Left | two tabs. **Chats** lists the chats, newest first, with a new chat button. **Actions** is the current chat's actions, one card each |
| Chat header | a plus button for a new chat, then **Notifications** and **Settings** |
| Chat, during a turn | a list under the message: one line per action as it starts and ends, the model waiting between them, and the time taken |
| Chat (centre) | the input box and the agent's replies. Its header holds the Settings button |
| Live browser (right) | the newest frame of the browser the agent is driving, and links to the run's report, video and folder once the run has finished |

Each card under Actions shows the action's result or error, and opens to show
its arguments and its number in the run. A card says what can be done about it:
read-only actions have nothing to undo, a click or key press cannot be put back,
and an action that changed a value offers **Revert**. The card's state is in
place or put back. After a put back it offers **Apply again**, and it lists each
put back and re-application with its time. What can be put back, and what
cannot, is in decision
[0005](decisions/0005-what-can-be-put-back.md) and in the README.

While a turn runs the chat lists each action as the agent takes it. The window
reads the turn's state between calls (`turn_state`), so nothing is pushed to it.
The Send button becomes Stop. It sets a flag that the chat loop reads before its
next action, so the action in flight finishes first and everything that ran
stays in the audit log.

The live pane is a mirror of the agent's own Chrome, not a second browser.
One session means the app cannot drift out of sync with what the agent is doing,
and nothing re-authenticates.

## Settings

Settings is one dialog with four sections. It opens on the section that matters:
Store until a store is saved, then Model.

| Section | What it holds |
| --- | --- |
| Store | the store address, and the one-time sign-in. The app cannot sign in for you. On start the app opens the control panel and asks `bc_login` whether it is signed in, and the status bar shows `Connected`, `Signed out` or `Not set up` |
| Model | the model in use, the list of models to choose from, and the model server |
| Updates | the installed version, a check against the latest release, and the install |
| Dependencies | Chrome, ffmpeg and the llama.cpp server, with the action for each |

## The chat agent

`agent.rs` is deliberately small: it hands the manager's own tool schemas to the
model, runs whatever the model asks for, feeds the results back, and stops when
the model answers or after twelve steps. Its prompt carries rules learned the
hard way:

- **reading is not doing**: a filter or a change needs the acting tool, not
  just a page read;
- **every number in an answer must come from a tool result in that turn**, or
  the model must say it did not query;
- on finishing, state what was done, what the last result showed, and anything
  that failed.

Verified against the local model, both cases:

| Ask | Tool chain the model produced |
| --- | --- |
| "Where am I?" | `bc_status`, then an answer with the store and section |
| "Go to products, filter to terrarium, which products remain" | `bc_goto`, `bc_type` (label and submit), `bc_query`, then an answer with the two Orbit Terrarium products |

A 7B model completes these, and still takes the odd detour. That is why the app
shows every step instead of only the answer.

## Models

The models the chat can run on are one list, `CATALOG` in `models.rs`. Each entry
has an id, a display name, the file it downloads to, its size, its licence and a
note. The list is the only place a model is described. The window, the download
and the server all read it.

The chosen model is saved in `settings.json` in the app's data directory. The
default is `qwen2.5-7b-instruct`. A saved id that is no longer in the catalog
falls back to the default.

| Model | Size (Q4_K_M) | Licence | Chat turns passed, of four |
| Qwen2.5 7B Instruct (the default) | 4.68 GB | Apache 2.0 | 3 of 4 |
| Qwen3.5 4B | 2.74 GB | Apache 2.0 | 4 of 4 |
| Qwen3 4B Instruct (2507) | 2.50 GB | Apache 2.0 | 2 of 4 |
| Ministral 3 3B Instruct | 2.15 GB | Apache 2.0 | 4 of 4 |
| Gemma 4 E2B | 3.11 GB | Gemma Terms of Use | 3 of 4 |
| Qwen3.5 9B | 5.68 GB | Apache 2.0 | 4 of 4 |

The app marks a model as downloaded once its file reaches 95% of the published
size. A download writes to a `.part` file and renames it when the last byte
lands, so a stopped download never looks complete.

A model passes when `BC_E2E=1 cargo test --release --test agent_loop --
--test-threads=1` completes against it: four turns against a signed-in store. To
try another model, start `llama-server` on its file, then run that suite. When it
has run, set `tests` in the catalog to `passed` or `failed`, write the note to
say what it did, and update this table.

The default stays `qwen2.5-7b-instruct`. It is the model the three task turns
were written against. Changing the default is a decision for the person who
uses the app. Three smaller models passed all four turns in this run.

Each model was run once, on 2026-12-22. Each test model was downloaded, tested,
and its file removed afterwards. A small model varies between runs, so a second
run can differ.

| Model | Where am I | Filter the list, name the products | Open another section | Find an earlier action, put it back |
| --- | --- | --- | --- | --- |
| Qwen2.5 7B Instruct | passed | passed | passed | failed: it put back the wrong action |
| Qwen3.5 4B | passed | passed | passed | passed |
| Qwen3 4B Instruct (2507) | passed | passed | failed: it answered without moving | failed: it could not find the action |
| Ministral 3 3B Instruct | passed | passed | passed | passed |
| Gemma 4 E2B | passed | passed | passed | failed: it could not find the action |
| Qwen3.5 9B | passed | passed | passed | passed |

## What the app does for you

The app does every step it can do itself. It never asks you to unpack an archive
or move a file.

| Need | How the app gets it |
| --- | --- |
| manager binary | ships inside the app bundle. On every start the app compares the bundled copy with the one in its data directory and replaces it when they differ, so the app and the manager it starts are always the same build |
| Chrome | looked up at the usual path per platform, or through `BC_CHROME`. It is never installed by the app. Settings names the command and opens the download page |
| ffmpeg | looked up on the search path. When missing, Settings installs it through Homebrew, winget or scoop. On Linux it names the command |
| llama.cpp server | downloaded from the newest llama.cpp build that carries an archive for this platform, unpacked into `llama.cpp/` in the data directory and started. Nothing is left for you to do |

A desktop session starts with a short `PATH` that leaves out Homebrew and
`~/.local/bin`. The app adds `/opt/homebrew/bin` and `/usr/local/bin` on macOS
when it looks for a tool, and starts the manager with that same path, so the
manager finds ffmpeg the same way.

llama.cpp releases changed shape. Its builds are released one per build number,
tagged `b<number>`, and carry `llama-b<number>-bin-<platform>.tar.gz` or `.zip`.
The release the API calls "latest" can hold no binaries at all. The app reads the
newest twenty releases and takes the first build with the right archive. There
is no Intel Mac build, so on an Intel Mac the app uses a `llama-server` you
install yourself.

## Chats

A chat keeps its messages, what the model was told, and the actions its turns
made. `chats.rs` saves them to `chats.json` in the data directory. A chat is
named after the first thing said in it, and an unused chat is reused rather than
adding another. The model is only shown the current chat's actions as ones it
can undo. While a turn runs, chats cannot be switched.

An action is recorded as its run and its number in that run. The window reads it
from the run's audit log, so it is still listed after the app restarts. It can
only be reverted while its run is the current one, and its entry says so when it
is not.

## Notifications


Anything the app does on its own is one operation: a download, an install, a
model load, an update. `ops.rs` gives each a number, a state, the bytes seen so
far, and its own log lines.

Every change is appended to `operations.jsonl` in the data directory. The
window reads that file twice a second and draws what it finds, so there are no
events to subscribe to and a missed one cannot leave the window showing the
wrong state. A finished one can be dismissed, or all at once. Dismissals are
remembered in the window. The file holds the newest fifty operations. One that was still
running when the app quit shows as interrupted.

When an operation ends, the window says so. A success disappears after a few
seconds. A failure stays until dismissed, shows the reason and has a link to
the operation's log. The notices appear above an open Settings dialog.

## Updates

The app compares its version with the repository's latest release and picks the
one download for the platform: the universal macOS app zip, the Windows setup
program, or the Linux AppImage. It offers to install only when the release is
newer than the installed version.

On macOS the install replaces the app where it is:

1. download the zip into a temporary folder;
2. unpack it and check that it holds an app bundle;
3. move the running app aside as `<name>.app.previous`;
4. move the new bundle into place;
5. start a small shell process that waits two seconds and opens the new app, then
   exit.

The new app deletes the `.previous` bundle when it starts. If the new app
cannot be moved into place, the old one is moved back. If the folder is not
writable, the app says so and asks you to move it to Applications.

Nothing checks a signature. The download comes over HTTPS from this
repository's release, and that is the only check. See decision
[0004](decisions/0004-macos-updates-in-place.md).

On Windows and Linux the app opens the release page, because an installer has
to run there.

`BCM_RELEASES_URL` points the release lookup at another address, and
`BCM_INSTALL_UPDATE_AT_START=1` makes the app install the newest release as soon
as it starts. Both exist so the in-place update can be tested against a local
release without touching the published one.

## What was checked, on what

- macOS, Apple Silicon: the built app starts, copies its bundled manager and
  connects to it. The in-place update was run against a local release: 0.1.4
  replaced itself with 0.1.5 from a local zip, restarted as 0.1.5 and removed
  the old bundle (2026-12-22).
- The window in a browser, on fixed data: twenty-three checks in
  `app/tests/ui.test.mjs` cover the title bar, settings, the dependency list,
  the operations list, update offers, the store setup, a turn listing its
  actions, the stop button and putting an action back.
- Putting actions back on the signed-in store, through one manager process:
  `tests/revert_live.rs` types into the products filter, puts it back, applies
  it again, refuses the original after that, goes back to a page, and refuses a
  click (2026-12-22).
- Linux: on clean Ubuntu 22.04 containers, the published 0.1.3 `.deb` installs as
  `big-commerce-manager` and `/usr/bin/bigcommerce-manager-app` runs under Xvfb
  for 20 seconds without an error, and the `.AppImage` does the same for 25
  (2026-12-18).
- Windows: the published 0.1.3 installer installs silently and the app stays
  running for 20 seconds on a clean `windows-latest` runner
  (`.github/workflows/windows-smoke.yml`, started from the Actions page).
- The live chat suites passed against a signed-in store with Qwen2.5 7B
  Instruct: every tool answers, and the chat completes the filter turn and a
  navigation turn.

Not checked since the changes of 2026-12-22: the Linux and Windows builds of
the app, and the Intel Mac build.

## The GIFs

`docs/media/app/app-tour.gif` and the GIFs under `docs/media/changelog/` are
recorded from the built app in `?mock=1` mode by `app/scripts/record-gifs.mjs`.
Playwright drives the real markup and the real styles, so what a GIF shows is
what ships. One scene is named after each changelog entry that changes the
window. Re-record after a UI change:

```bash
cd app
npx vite build
node scripts/record-gifs.mjs put-an-action-back    # one scene
node scripts/record-gifs.mjs all                  # every scene and the tour
```

A run on the store is recorded by `scripts/record-operation.py` from the
manager's own screencast. The rules for both are in the
[changelog-and-gifs](agents/skills/changelog-and-gifs.md) skill.

## The logo and colours

The app uses the dark version of the B2B Edition mark: the blue to teal gradient
on `#121118`. The mark's shape comes from the public logo mark on
bigcommerce.com. The project is not affiliated with or endorsed by BigCommerce.
The mark is used because the app drives their product.

`app/public/logo.svg` is the one source of the logo. The window shows it, the
HTML report embeds it, and `node scripts/make-icons.mjs` (run in `app`) makes
every app icon from it.

| Token | Value | Used for |
| --- | --- | --- |
| `--bg` | `#121118` | the window and report background |
| `--primary` | `#4B3DF5` | the selected tab and filled buttons |
| `--accent`, `--ok` | `#9D8CFF` | active, connected, done |
| `--idle` | `#7D8194` | inactive: signed out, not loaded, not set up |
| `--bad` | `#FF8A80` | failed |

## Releases

Pushing a `v*` tag runs `.github/workflows/release.yml`, which builds the app on
Linux and Windows and attaches the bundles to the release. Each job builds the
manager first, because it ships inside the app. The macOS app is built on a Mac
with `app/scripts/build-macos.sh` and uploaded to the same release.

```bash
git tag -a v0.2.0 -m "BigCommerce Manager 0.2.0"
git push origin v0.2.0
```

The signing setup and the Windows smoke run are in [maintaining.md](maintaining.md).

## Tests

```bash
cd app/src-tauri
cargo test                       # models, updates, operations and dependencies
BC_E2E=1 cargo test --test handshake    # the manager answers over MCP
BC_E2E=1 cargo test --release --test agent_loop -- --test-threads=1   # four real turns. One puts an action back
```

The live suites need a signed-in store. `agent_loop` also needs llama-server
running on 8081 with a model.

The results of each model are in the models table above.

```bash
cd app
npx vite build && node --test tests/ui.test.mjs
```

The window test runs the built assets in Chrome with `?mock=1`, which replaces
the app's commands with fixed answers. It needs no manager and no model server.
