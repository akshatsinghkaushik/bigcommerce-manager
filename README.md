# <img src="app/public/logo.svg" width="28" alt=""> bigcommerce-manager

Drive the BigCommerce control panel by asking. A desktop app with a local agent,
and an MCP server for any agent you already use. Every action is recorded and
can be reviewed.

## Desktop app

![The desktop app: chat, actions, reverting an action, chats and models](docs/media/app/app-tour.gif)

## MCP server

![An agent's tool calls beside the control panel pages they open](docs/media/mcp-tour.gif)

```mermaid
flowchart LR
  you([You]) --> app[Desktop app<br/>llama.cpp or Ollama]
  you --> agent[Your MCP agent]
  app --> server[bigcommerce-manager]
  agent --> server
  server --> chrome[Its own Chrome] --> panel[Control panel]
  server --> record[(Audit log, report, video)]
```

## Install the app

Download from the [releases page](https://github.com/akshatsinghkaushik/bigcommerce-manager/releases).

| System | File |
| --- | --- |
| macOS (Intel and Apple Silicon) | `...universal-macos.app.zip` or `.dmg` |
| Windows | `...x64-setup.exe` or `.msi` |
| Linux | `...amd64.AppImage` or `.deb` |

The builds are not signed, so your system warns the first time. Then open
**Settings**:

| Step | Do this |
| --- | --- |
| 1. Store | save the store address, open the sign-in window, sign in once |
| 2. Model | pick a llama.cpp model to download and run on your computer, or an Ollama model already on this computer or on Ollama Cloud |
| 3. Dependencies | install what is missing. Chrome you install yourself |

## What the app gives you

| Part | What it does |
| --- | --- |
| Chats | separate conversations, each with its own actions |
| Actions | every call, its result, and **Revert** where possible |
| Run viewer | live browser, report, video, run log and every asset of the run, inside the window |
| Notifications | downloads, installs, model loads and updates, with logs |
| Status bar | store, sign-in state, model |
| Updates | macOS replaces the app in place. Windows and Linux open the download |

### Reverting

| Action | Can be reverted |
| --- | --- |
| Typed text, checkbox, select choice, move to another page | yes, and the revert can be reverted |
| Click, key press, file upload | no, it may have saved, sent or deleted |
| Reading a page | nothing to revert |

A revert changes what is on the page. It does not undo a change already saved.
If the action was on another page, that page is reopened and unsaved entries are
lost.

## Use it from your agent

```bash
git clone https://github.com/akshatsinghkaushik/bigcommerce-manager
cd bigcommerce-manager
./scripts/install.sh          # Windows: scripts/install.ps1
bigcommerce-manager config --store https://store-abc.mybigcommerce.com
bigcommerce-manager login open    # sign in, then:
bigcommerce-manager login done
```

```json
{ "mcpServers": { "bigcommerce-admin": { "command": "/Users/you/.local/bin/bigcommerce-manager" } } }
```

## Tools

| Tool | Use |
| --- | --- |
| `bc_status` | where am I, browser, run |
| `bc_login` | sign in once, check, restart the browser |
| `bc_open`, `bc_goto` | go to a page |
| `bc_page`, `bc_read`, `bc_find` | read the screen |
| `bc_query` | a table or list as rows |
| `bc_click`, `bc_click_at` | click an element, or a point |
| `bc_type`, `bc_select`, `bc_key`, `bc_scroll` | fill and move |
| `bc_check`, `bc_check_many` | checkboxes |
| `bc_upload` | attach a file |
| `bc_wait` | wait for a selector, text or URL |
| `bc_next_page` | turn a paginated list |
| `bc_revert` | put back what an action replaced |
| `bc_screenshot` | save the page into the run |
| `bc_session` | log, status, stop (builds reports and video) |
| `bc_nav`, `bc_access` | control panel map, role access |
| `bc_config` | show or set the store |

## If something goes wrong

| Symptom | Fix |
| --- | --- |
| `Signed out` or no store | Settings, Store |
| Chat says the model is not answering | Settings, Model, Load model, or check the Ollama server / cloud key |
| A download stopped | press Download again |
| Chrome missing | install Chrome, or set `BC_CHROME` |
| `browser_launch` error | `bigcommerce-manager login restart` |
| No video | install ffmpeg in Settings, Dependencies |
| `stale_ref` | call `bc_page` again |
| `not_revertible`, `not_the_newest` | see [Reverting](#reverting) |
| Update cannot write | move the app to Applications |
| Intel Mac model server | install llama.cpp yourself |
| Ollama model is greyed out | it cannot call tools; pull a tool-capable model |
| Ollama Cloud needs an API key | Settings, Model, Ollama, paste a key from ollama.com |

## Configuration

`~/.config/bigcommerce-manager/config.json`, or these variables:

| Variable | Effect |
| --- | --- |
| `BC_STORE_URL` | store to drive |
| `BC_PROFILE` | Chrome profile folder |
| `BC_HEADLESS=0` | visible window |
| `BC_CHROME`, `BC_FFMPEG` | paths to each |
| `BC_RECORD=0` | no video |
| `BC_KEEP_FRAMES=1` | keep raw frames |
| `BC_TRACE=1` | log DevTools calls |
| `OLLAMA_HOST` | local Ollama address, default `http://127.0.0.1:11434` |
| `OLLAMA_CLOUD_URL` | Ollama Cloud base, default `https://ollama.com/v1` |
| `OLLAMA_API_KEY` | Ollama Cloud key, overrides the one saved in settings |

## Docs

| Read | For |
| --- | --- |
| [docs/app.md](docs/app.md) | the app |
| [docs/architecture.md](docs/architecture.md) | how the driver works |
| [docs/audit-and-reports.md](docs/audit-and-reports.md) | what a run records |
| [docs/operations/](docs/operations/README.md) | task recipes |
| [docs/features/](docs/features/README.md) | every control panel page and its support |
| [docs/maintaining.md](docs/maintaining.md) | refreshing, releasing |
| [docs/decisions/](docs/decisions/README.md) | why |
| [AGENTS.md](AGENTS.md) | building, testing, rules |
| [CHANGELOG.md](CHANGELOG.md) | changes, with GIFs |

## Develop

Rust 1.92+, Node 22, Chrome.

```bash
cargo build --release && cargo test
cd app && npm install && npm run tauri dev
cd src-tauri && cargo test
cd .. && npx vite build && node --test tests/ui.test.mjs
cd .. && python3 scripts/check-docs.py
```

Run `scripts/install-hooks.sh` once. Store and model tests are in
[AGENTS.md](AGENTS.md).

## Safety and limits

- You sign in yourself. The tool uses its own Chrome profile.
- Deleting, publishing, charging and emailing are confirmed with you first.
- Every call is recorded, including failed ones.
- Admin-level control panel only. Cross-origin frames are out of reach.
- Updates come over HTTPS from this repository and are not signature checked.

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
