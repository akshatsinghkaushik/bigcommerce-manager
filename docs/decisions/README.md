# Decisions

One file per decision that a future agent would otherwise have to re-derive.
A decision record is for a choice between approaches; a fix belongs in the
changelog and the prose doc that owns the topic (see
`docs/agents/skills/keeping-docs-current.md`).

Copy this template to `NNNN-short-title.md` and add a row to the index.

```markdown
# NNNN. Title

Date: YYYY-MM-DD
Status: accepted | superseded by NNNN

## Context

What forced a choice. Measurements or failures, not intentions.

## Decision

What was chosen, in one or two sentences.

## Consequences

What gets better, what gets worse, and what a future agent must not undo
without reading this.
```

## Index

| # | Decision | Status |
| --- | --- | --- |
| [0001](0001-local-model-is-7b.md) | The local chat model is Qwen2.5 7B Q4_K_M | accepted |
| [0002](0002-refs-are-pinned.md) | A ref is valid only on the page it was scanned from | accepted |
| [0003](0003-macos-universal-and-windows-smoke.md) | macOS ships universal, built locally; Windows releases are smoke-run in CI | accepted |
| [0004](0004-macos-updates-in-place.md) | macOS updates replace the app in place | accepted |
| [0005](0005-what-can-be-put-back.md) | Values and page moves can be put back. A click cannot | accepted |
