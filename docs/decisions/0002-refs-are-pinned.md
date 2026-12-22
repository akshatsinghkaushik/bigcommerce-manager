# 0002. A ref is valid only on the page it was scanned from

Date: 2026-12-17. Status: accepted.

**Problem:** a ref is a position. After a navigation the same position is a
different element, and a model clicked the wrong one believing it had filtered.

```mermaid
flowchart LR
    scan[bc_page stores frame URLs,<br/>element count, text length] --> use{Same now?}
    use -->|yes| act[act]
    use -->|no| stale[stale_ref]
```

| Consequence | |
| --- | --- |
| Any navigation or re-render drops refs | intended. Read the page again |
| A ticking page drops refs often | still intended |
| Refs from an earlier run | refused |
| Never | loosen the check to make a flaky turn pass |
