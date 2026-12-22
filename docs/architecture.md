# Architecture

One Rust binary and one Chrome it owns. MCP over stdio. No other service.

```mermaid
flowchart LR
    A[Agent or CLI] -->|MCP over stdio| S[bigcommerce-manager]
    S -->|DevTools protocol| C[Headless Chrome]
    C --> P[Control panel]
    S --> R[(Run folder)]
    R --> V[video.mp4] & H[report.html] & M[report.md]
```

**Why a browser and not the API:** the panel has features the public APIs lack,
and the agent gets exactly the signed-in person's permissions.

## Frames

Every section renders in a same-origin iframe.

```mermaid
flowchart TB
    T[Top document] --> N[Navigation and header]
    T --> I["#content-iframe"]
    I --> L["Legacy screen: /admin/index.php?ToDo=..."]
    I --> R["React screen: /manage/microapps/ng-*"]
```

| Part | How it works |
| --- | --- |
| Probe | `src/probe.js`, injected with `Runtime.evaluate`, walks every frame and returns JSON |
| Ref | a frame index and child path. It fails with `stale_ref` once the page changes |
| Click | real `Input.dispatchMouseEvent` at the element's position, not a synthetic event |
| Typing | focus, empty through the native setter, then `Input.insertText` |

## One click

```mermaid
sequenceDiagram
    participant A as Agent
    participant S as Server
    participant C as Chrome
    A->>S: bc_click ref 12
    S->>C: locate the element
    C-->>S: x, y, name, role
    S->>C: mouse press at x, y
    S->>C: page signature, until stable
    S-->>A: clicked link "Add" and the requests it made
```

## Waiting and the browser

| Rule | Why |
| --- | --- |
| A blank `#content-iframe` is not ready | the shell mounts it from script |
| Three quiet samples before "done" | React screens mount in bursts |
| A second process joins the running Chrome | CLI and MCP share one window |
| A browser that stops answering is replaced | waiting would hang every call |

Chrome runs `--headless=new` on `~/.local/share/bigcommerce-manager/profile`.

## Source

| File | Job |
| --- | --- |
| `src/main.rs` | CLI, crawler and inventory commands |
| `src/mcp.rs` | tool schemas and dispatch |
| `src/ops.rs` | the operations, each audited |
| `src/browser.rs` | Chrome, DevTools, input, network capture |
| `src/probe.js` | the in-page half |
| `src/session.rs` | run folder, video, reports |
| `src/inventory.rs` | writes `docs/features/` |
| `src/changelog.rs` | watches the public changelog |

What a run records: [audit-and-reports.md](audit-and-reports.md).
