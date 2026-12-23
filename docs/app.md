# The desktop app

A window over the same manager binary the CLI and other agents use.

![The app: chat, actions, reverting, chats and models](media/app/app-tour.gif)

```mermaid
flowchart LR
    W[Window] -->|commands| T[Tauri backend]
    T -->|MCP| M[manager] --> C[Chrome]
    T -->|HTTP| L[llama-server] --> G[(model file)]
    T -->|HTTP| O[Ollama local or Cloud] --> M2[(Ollama models)]
    T --> D[(chats, settings, operations)]
    T -->|bcm://| R[(newest run folder)]
```

| File | Job |
| --- | --- |
| `app/src/main.js`, `audit.js` | the window and the action trail |
| `app/tests/ui.test.mjs` | the window in a browser, on fixed data |
| `src-tauri/src/agent.rs`, `guard.rs` | the chat loop and its rules |
| `src-tauri/src/chats.rs` | chats and their actions |
| `src-tauri/src/models.rs`, `llama.rs`, `ollama.rs` | model catalog, llama.cpp server, Ollama lists |
| `src-tauri/src/deps.rs`, `update.rs`, `ops.rs` | dependencies, updates, operations |
| `src-tauri/src/mcp.rs`, `live.rs` | manager client, live view and run file protocol |

## Running it

```bash
cd app
npm install
npm run tauri dev      # or: npm run tauri build
```

![The app: actions, chat, live browser](../docs/media/app/app-tour.gif)

| Part | What it holds |
| --- | --- |
| Title bar | logo and name. No buttons. Drag it to move the window |
| Left | **Chats**, and **Actions** for the current chat |
| Chat header | new chat, **Notifications**, **Settings** |
| Centre | messages, each turn's actions as they happen, Send or Stop |
| Right | the run viewer: **Live**, **Report** (HTML or markdown), **Video**, **Run log** and **Assets**, all inside the window |
| Status bar | store, sign-in state, model |

## Settings

Settings is one dialog with four sections. It opens on the section that matters:
Store until a store is saved, then Model.

| Section | What it holds |
| --- | --- |
| Store | the store address, and the one-time sign-in. The app cannot sign in for you. On start the app opens the control panel and asks `bc_login` whether it is signed in, and the status bar shows `Connected`, `Signed out` or `Not set up` |
| Model | the model in use; llama.cpp models to download, Ollama models on this computer, Ollama Cloud models and the cloud API key |
| Updates | the installed version, a check against the latest release, and the install |
| Dependencies | Chrome, ffmpeg and the llama.cpp server, with the action for each |

## The chat agent

```mermaid
flowchart LR
    U[Your message] --> D{Delete, publish or<br/>undo a click?}
    D -->|yes| Q[App answers or asks you]
    D -->|no| M[Model picks a call] --> G{Allowed?}
    G -->|no| M
    G -->|yes| R[Manager runs it] --> M
    M -->|no more calls| A[Answer]
```

| Limit | Value |
| --- | --- |
| Replies per turn | 12 |
| Calls per turn | 16 |
| Same call twice running | refused |

A turn can be stopped. The action in flight finishes and stays in the log.

## Run viewer

![Report, run log, assets and the asset preview](media/changelog/viewer.gif)

| Panel | What it shows |
| --- | --- |
| Live | the frame the agent's Chrome last sent, while a run is going |
| Report | `report.html` in a frame, or the same report as rendered `report.md` |
| Video | `video.mp4` with playback controls |
| Run log | every action in `audit.jsonl`: time, tool, result, duration, arguments, network and a screenshot |
| Assets | every file the run produced, with previews and sizes. Images and videos open in a lightbox; text opens as a readable file |

Run files are served by the app's own `bcm://` protocol, which only reads inside
the newest run folder. **Open run folder** is the one button that leaves the app.

## Models

![Choosing a model](media/changelog/models.gif)

One list, `CATALOG` in `models.rs`, describes the llama.cpp models. The choice is
saved in `settings.json` as a catalog id, `ollama-local:<name>` or
`ollama-cloud:<name>`. An unknown saved id falls back to the default.

| Model | Size (Q4_K_M) | Licence |
| --- | --- | --- |
| Qwen2.5 7B Instruct (default) | 4.68 GB | Apache 2.0 |
| Qwen3.5 4B | 2.74 GB | Apache 2.0 |
| Qwen3 4B Instruct (2507) | 2.50 GB | Apache 2.0 |
| Ministral 3 3B Instruct | 2.15 GB | Apache 2.0 |
| Granite 4.1 3B | 2.10 GB | Apache 2.0 |
| Gemma 4 E2B | 3.11 GB | Gemma Terms of Use |
| Qwen3.5 9B | 5.68 GB | Apache 2.0 |

A download writes to a `.part` file and renames it at the end. A file counts as
present at 95% of its published size.

### Ollama

![Ollama on this computer and Ollama Cloud](media/changelog/ollama.gif)

| Source | How the app uses it | Needs |
| --- | --- | --- |
| Ollama on this computer | lists `OLLAMA_HOST` (default `http://127.0.0.1:11434`), calls its `/v1/chat/completions`. Nothing is downloaded or loaded by the app | Ollama running, a model that supports tools |
| Ollama Cloud | lists `https://ollama.com/v1/models` and calls `/v1/chat/completions` with the API key | an API key from ollama.com, pasted under Settings, Model, Ollama |

A local Ollama model whose capabilities do not include `tools` is listed but
greyed out with "no tool support". An Ollama Cloud model whose capabilities are
not reported is greyed out as "tool support unknown" until they are known. `OLLAMA_API_KEY` overrides the saved key and
`OLLAMA_CLOUD_URL` moves the cloud base. The key is stored in `settings.json`
with mode 600 and is never shown again in the window.

Every model on offer must pass every operation 15 times, so none is marked as
better tested than another.

| Test | Command | Needs |
| --- | --- | --- |
| Every operation, every llama.cpp model | `scripts/eval-models.sh -n 15 all` | the model files. No store |
| Every operation, one Ollama model | `scripts/eval-models.sh -n 15 ollama-local:<name>` | Ollama running with that model |
| Every operation, Ollama Cloud | `OLLAMA_API_KEY=... scripts/eval-models.sh -n 15 ollama-cloud:<name>` | an API key. No store |
| Turns on a real store | `cd app/src-tauri && BC_E2E=1 cargo test --release --test agent_loop -- --test-threads=1` | a signed-in store and a running server |

What the app does so a small model cannot get it wrong:

| Model habit | What the app does |
| --- | --- |
| leaves out Enter on a filter | presses it |
| names a field nearly right | finds the field and repeats the call |
| answers without reading the list | reads it and hands over the rows |
| says a task is done without doing it | tells it to make the call |
| clicks to "undo", or deletes unasked | refuses the call, or asks you |
| repeats one call over and over | refuses the repeat, caps the turn |
| reads the page again and again | withholds the page read for one step |
| leaves the page to answer a question about it | offers only tools that read |
| clicks or ticks a file field | offers no control for a plain attach request, and attaches the file itself if the model does not |

## What the app does for you

| Need | How the app gets it |
| --- | --- |
| manager binary | shipped in the bundle, copied to the data folder whenever it differs |
| Chrome | found at its usual path or `BC_CHROME`. Never installed for you |
| ffmpeg | installed through Homebrew, winget or scoop. On Linux the command is shown |
| llama.cpp server | newest build with an archive for your platform, unpacked and started |

| Watch for | Handling |
| --- | --- |
| Desktop apps get a short `PATH` | the Homebrew folders are added on macOS |
| llama.cpp "latest" can have no binaries | the newest twenty releases are searched |
| No Intel Mac server build | install llama.cpp yourself |

## Chats

![Starting a chat and going back](media/changelog/chats.gif)

| Rule | Detail |
| --- | --- |
| Stored in | `chats.json`: messages, model history, actions |
| Title | the first thing you say |
| New chat | an unused one is reused |
| Actions | run and number, so they survive a restart |
| Reverting | only while their run is current |
| Undo by the agent | only this chat's actions |

## Notifications

![Reading and dismissing a notification](media/changelog/notifications.gif)

```mermaid
flowchart LR
    W[download, install,<br/>model load, update] --> F[(operations.jsonl)]
    F -->|read twice a second| N[Notifications] --> D[Dismiss]
```

The newest fifty are kept. One cut off by quitting shows as interrupted.
Failures stay on screen with their reason and log.

## Updates

![Installing an update](media/changelog/update.gif)

On macOS the app replaces itself. Windows and Linux open the download.

```mermaid
flowchart LR
    a[Download zip] --> b[Unpack and check] --> c[Move app aside] --> d[Move new app in] --> e[Restart]
    d -->|fails| f[Old app restored]
```

| Note | |
| --- | --- |
| Offered | only for a newer version |
| Signature | none. HTTPS from this repository is the only check ([0004](decisions/0004-macos-updates-in-place.md)) |
| Testing | `BCM_RELEASES_URL`, `BCM_INSTALL_UPDATE_AT_START=1` |

## Look

| Token | Value | Used for |
| --- | --- | --- |
| `--bg` | `#121118` | background |
| `--primary` | `#4B3DF5` | selected tab, main buttons |
| `--accent`, `--ok` | `#9D8CFF` | active, connected, done |
| `--idle` | `#7D8194` | signed out, not loaded, not set up |
| `--bad` | `#FF8A80` | failed |

The logo is the dark B2B Edition mark. `app/public/logo.svg` is its one source;
`node scripts/make-icons.mjs` makes the icons. The project is not affiliated
with or endorsed by BigCommerce. The title bar is 28px on macOS, level with the
window buttons.

## Build, test and release

| Do | Command |
| --- | --- |
| Run | `cd app && npm run tauri dev` |
| Logic tests | `cd app/src-tauri && cargo test` |
| Window tests | `cd app && npx vite build && node --test tests/ui.test.mjs` |
| Record GIFs | `cd app && node scripts/record-gifs.mjs <scene or all>` |
| Release | [maintaining.md](maintaining.md) |

## Last checked

| Where | What | When |
| --- | --- | --- |
| macOS, Apple Silicon | install, in-place update from a published release | 2026-12-22 |
| Signed-in store | putting actions back | 2026-12-22 |
| Windows runner | published installer starts | 2026-12-22 |
| Ubuntu 22.04 | `.deb` and `.AppImage` start | 2026-12-18 |

Not checked: Intel Mac.
