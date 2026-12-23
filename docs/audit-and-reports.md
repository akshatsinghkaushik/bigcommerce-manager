# Audit and reports

Every call is recorded. Stopping a run builds a report for you, one for your
agent, and a video.

![A run report](media/changelog/report-theme.gif)

## Run folder

`~/.local/share/bigcommerce-manager/sessions/<run>/`

| File | What it is |
| --- | --- |
| `audit.jsonl` | one line per call, append only |
| `steps/` | a screenshot of each call that could change the page |
| `frames/` | screencast frames, removed once the video is built |
| `video.mp4` | the run, each frame held for its real time |
| `report.html` | the timeline for a person |
| `report.md` | the same as markdown, with a JSON record |
| `refs.json`, `session.json` | last page scan, label and start time |

The current run is shared between processes and lapses after six idle hours.

```bash
bigcommerce-manager session log
bigcommerce-manager session list
bigcommerce-manager session stop
```

## One audit line

```json
{"seq":13,"at":"2026-12-16T10:22:04Z","ms":812,"tool":"type",
 "args":{"text":"Filter by Keyword","value":"terrarium","submit":false},"ok":true,
 "section":"products","url":"https://store-abc.mybigcommerce.com/manage/products",
 "summary":"typed into \"Filter by Keyword\"","screenshot":"steps/013-type.png",
 "error":null,"network":[],"reverts":null,
 "undo":{"kind":"text","name":"Filter by Keyword","before":"","after":"terrarium"}}
```

| Field | Meaning |
| --- | --- |
| `seq` | number within the run |
| `ok`, `error` | outcome |
| `summary` | one line a person can read |
| `screenshot` | only for calls that could change the page |
| `network` | requests this call caused |
| `undo` | what the action replaced, or `null` |
| `reverts` | on a revert, the `seq` it put back |

## What can be reverted

| `undo.kind` | Holds | Recorded by |
| --- | --- | --- |
| `text` | `name`, `before`, `after` | `type` |
| `checked` | `name`, `before`, `after` | `check` |
| `checked_many` | `items` | `check_many` |
| `selected` | `name`, `before`, `after` | `select` |
| `location` | `before`, `after` | `open`, `goto` |

Clicks, key presses, uploads and reads record none; the rules are owned by
decision [0005](decisions/0005-what-can-be-put-back.md).

```mermaid
flowchart LR
    a["#2 type"] -->|bc_revert 2| b["#3 revert: put back"]
    b -->|bc_revert 3| c["#4 revert: applied again"]
```

Only the newest line in a chain can be reverted; see decision
[0005](decisions/0005-what-can-be-put-back.md).

## Network

| Kept | Dropped |
| --- | --- |
| XHR, fetch and document requests under `/manage`, `/admin`, `/api` | images, fonts, styles, scripts, beacons, `204`s, the shell's own calls |

Repeats within one step are folded. `report.md` draws them:

```mermaid
sequenceDiagram
    participant A as Agent
    participant B as Browser
    participant S as Server
    A->>B: clicked button "Filter"
    B->>S: GET /admin/products?page=1&limit=20
    S-->>B: 200
```

## Reports

| Report | Contents |
| --- | --- |
| `report.html` | steps, changes and failures, the video, one row per step, the requests. Dark, with the logo, one file |
| `report.md` | outcome, step table, failures quoted, requests, then the full record as JSON |

No video means ffmpeg is missing. The run still finishes.

A real sample: [media/sample-run/](media/sample-run/report.html).
