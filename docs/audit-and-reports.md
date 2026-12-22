# Audit and reports

Every tool call is recorded. When a run stops, three artefacts are built from
that record automatically: `report.html` for a person, `report.md` for an agent,
and `video.mp4` of the screen.

## The run folder

```
~/.local/share/bigcommerce-manager/sessions/2026-12-16-101500-run/
  audit.jsonl      one line per tool call, append only
  steps/           PNG of each call that could have changed the page
  frames/          screencast frames (removed once the video is built)
  video.mp4        the run, each frame held for its real duration
  report.html      the timeline, for a person
  report.md        the same run as markdown plus a JSON record, for an agent
  refs.json        the last page scan, so a restarted agent keeps its refs
  session.json     label and start time
```

A run is shared across processes through
`~/.local/state/bigcommerce-manager/current.json`, so a CLI call and an MCP
session land in the same folder. It lapses after six hours of inactivity, or when
`bc_session stop` finalises it.

## One audit line

```json
{"seq":12,"at":"2026-12-16T10:22:04Z","ms":812,"tool":"click",
 "label":"click \"Save\"","args":{"text":"Save"},"ok":true,
 "section":"products / add","url":"https://store-abc.mybigcommerce.com/manage/products/add",
 "summary":"clicked button \"Save\"","screenshot":"steps/012-click-save.png",
 "error":null,
 "network":[{"method":"POST","path":"/admin/index.php?ToDo=saveProduct","status":302,"ms":410,"kind":"Document"}]}
```

| Field | Meaning |
| --- | --- |
| `seq` | monotonic across the whole run, not per process |
| `at` | UTC, ISO 8601 |
| `tool` | the MCP tool or CLI verb |
| `args` | what was asked, minus anything that looked like a secret |
| `ok` | false for a failed step, with `error` filled in |
| `section` | control panel section and sub-page, parsed from the URL |
| `summary` | one line a person can read |
| `screenshot` | relative path, only for calls that could change the page |
| `network` | the calls this step caused, render noise removed |

## The network map

The server enables `Network.enable` on the page session and keeps only what an
operation actually asked for:

- kept: same-origin `XHR`, `Fetch` and `Document` requests under `/manage`,
  `/admin` or `/api`
- dropped: images, fonts, stylesheets, scripts, beacons, `204`s, and the shell's
  own bootstrap calls (`heartbeat`, `remote.php`, installed apps, store metadata,
  error envelopes)
- deduplicated within one step, so a page that posts the same error envelope
  three times is one line

Each step's calls appear in the audit line, in both reports, and in the payload
the tool returns, so an agent can see what its action provoked without a second
call.

`report.md` draws them as a Mermaid sequence diagram:

```mermaid
sequenceDiagram
    participant A as Agent
    participant B as Browser
    participant S as Server
    A->>B: clicked button "Filter"
    B->>S: GET /admin/products?page=1&limit=20
    S-->>B: 200
```

`report.html` lists the same calls as a table under the timeline.

## report.md

The agent-facing report: a header with the outcome, a step table, the failures
quoted verbatim, the network sequence and table, then the whole record as a
fenced JSON block. It is designed to be read in full or parsed:

```bash
python3 - <<'PY'
import json, re
md = open('report.md').read()
record = json.loads(re.search(r'```json\n(.*)\n```', md, re.S).group(1))
print(record['count'], 'steps,', record['failed'], 'failed')
PY
```

## report.html

The human report: three numbers at the top (steps, changes, failed), the video,
then one row per step with its page and a link to the screenshot, then the
network table. It is a single file with inline styles, light and dark, no
external assets except the video beside it. A failed step says `failed` in
words, not only in colour.

## The video

Frames come from `Page.startScreencast` while the run is live, and ffmpeg holds
each one for the time until the next. A quiet run therefore produces a short
video; a busy one produces a real recording. If ffmpeg is missing the run still
finishes and only the video is skipped, with the command to install it.

## A sample to look at

[docs/media/sample-run/](media/sample-run/report.html) holds a real four step run:
the HTML report, the markdown report, the video and the raw audit lines. It is
the fastest way to see the shape of the output before you produce one.

## Reading a run later

```bash
bigcommerce-manager session log      # last 50 audited steps
bigcommerce-manager session list     # recent runs
bigcommerce-manager session stop     # finalise: reports and video
```

## How a report looks

`report.html` is dark, with the logo in its header and the same colours as the
app. See [app.md](app.md#the-logo-and-colours).

## What an action replaced

An action that changes a value also records what it replaced, so a later call
can put it back. Two more fields hold that. They are `null` on every other line.

| Field | Meaning |
| --- | --- |
| `undo` | what the action replaced: the kind of change, the field's name, the value before and the value now |
| `reverts` | on a revert, the `seq` of the action it put back |

```json
{"seq":13,"tool":"type","args":{"text":"Filter by Keyword","value":"terrarium","submit":false},
 "ok":true,"undo":{"kind":"text","name":"Filter by Keyword","before":"","after":"terrarium"}}
```

| Kind | What it holds | Which actions |
| --- | --- | --- |
| `text` | `name`, `before`, `after` | `type` |
| `checked` | `name`, `before`, `after` | `check` |
| `checked_many` | `items`, each with `name`, `before`, `after` | `check_many` |
| `selected` | `name`, `before`, `after` | `select` |
| `location` | `before`, `after`: the addresses left and reached | `open`, `goto` |

A click, a key press, a file upload and a read record no `undo`. There is no
general way to put back a click, because it may have saved, sent or deleted
something.

A revert is an ordinary line with `tool` `revert`. It records what it put back
in its own `undo`, so the line can be reverted in turn. To find out whether an
action is in place or put back, start at its `seq` and follow the revert lines
that name it, then the ones that name them. Each revert flips the answer. The
newest line in that chain is the only one a revert accepts. See decision
[0005](decisions/0005-what-can-be-put-back.md).
