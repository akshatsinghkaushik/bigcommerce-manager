---
name: changelog-and-gifs
description: Keep the changelog at the level of one change, each entry explained in a sentence and shown in a GIF, and update every other doc and GIF that the change makes stale. Use when finishing any change to the app, a tool, a recipe or the docs, and when writing a release entry.
---

# The changelog and its GIFs

A changelog entry is finished when a reader can read two sentences and watch
a few seconds of what changed. An entry without them is not written yet.

## The rules

| Rule | Do this |
| --- | --- |
| One entry per change | Each change gets its own bullet under `[Unreleased]` in `CHANGELOG.md`. Never merge two changes into one bullet |
| Say what and why | One or two sentences: what a person sees or can do now, and why it changed. Plain words, no file names |
| Show it | Every entry that changes something a person can see has a GIF under it. An entry with nothing to show (a refactor, a test, docs) ends with "(no visible change)" |
| Keep the GIF small | At most 12 seconds and about 400 KB. Show the change, not the loading |
| Put it in one place | GIFs live in `docs/media/changelog/<entry>.gif`. The entry links to it with `![title](docs/media/changelog/<entry>.gif)` |
| Update what the change makes stale | Any other doc or GIF that shows the function you changed gets the same change, and its GIF is recorded again |
| Record as you go | Record the GIF in the same session as the change. Do not leave a list of GIFs to record later |

## Where a GIF comes from

| What changed | How to record it |
| --- | --- |
| the desktop app: a pane, a dialog, a button, a list | `cd app && node scripts/record-gifs.mjs <scene>` on the built app in mock mode |
| an MCP tool, a recipe, a run on the store | `python3 scripts/record-operation.py <name> <calls.json>` against the signed-in profile |
| a document only | No GIF. Write "(no visible change)" |

### The app

`app/scripts/record-gifs.mjs` drives the real markup and styles of the built app
with `?mock=1`, so the GIF shows what ships. A scene is a named list of clicks
and waits:

```bash
cd app && npx vite build
node scripts/record-gifs.mjs revert       # one scene
node scripts/record-gifs.mjs all          # every scene, and the app tour
```

Add a scene when you add something to the window. Put it in the `SCENES` list
with the steps that show the change, and name it after the changelog entry.

### The store

`scripts/record-operation.py` speaks to one manager process, as the app does,
so what is typed on one call is still there on the next. The calls file is a
JSON list of `[tool name, arguments]`:

```json
[
  ["bc_goto", { "path": "/manage/products" }],
  ["bc_type", { "text": "Filter by Keyword", "value": "terrarium" }],
  ["bc_revert", { "seq": 2 }]
]
```

```bash
python3 scripts/record-operation.py put-back-a-filter /tmp/calls.json
```

It records the run with the manager's own screencast, builds the video, cuts the
last seconds and writes `docs/media/changelog/<name>.gif`. A sequence number
in the calls refers to the action with that number in the run. Record only what
is safe on the store: typing into a filter, moving between pages, putting a
value back. Nothing that saves, sends, charges or deletes.

## What to check before finishing

| You changed | Also update | And record again |
| --- | --- | --- |
| a tool's name, inputs or refusals | its row in `README.md`, its description in `src/mcp.rs`, `docs/agents/skills/driving-the-control-panel.md` | the GIF in `docs/media/` for that operation |
| the window | `docs/app.md` and its tables | `docs/media/app/app-tour.gif` and the scene for the part you changed |
| a recipe in `docs/operations/` | the recipe and its index | the recipe's GIF |
| a model, a dependency or settings | the tables in `docs/app.md` | the model scene |
| the audit line or a report | `docs/audit-and-reports.md` | the sample run in `docs/media/sample-run/` |
| the sample GIFs | `docs/media/README.md` | `sh scripts/make-samples.sh` |

## Writing the entry

```
- **Put an action back.** Each typed value, checkbox, select choice and page
  change can be put back from the Actions tab, and a put back can itself be
  put back, which applies the original again.
  ![Putting a typed value back](docs/media/changelog/put-an-action-back.gif)
```

Good: the first sentence says what a person can do. The second says how it
behaves. The GIF shows it happening.

Not good: "Added revert functionality" (says nothing), "See `app/src/audit.js`"
(names a file, not a change), three changes in one bullet.

## The release

When a version is released, move the `[Unreleased]` entries under a new
`## [<version>] - <date>` heading. Leave the GIFs where they are.
