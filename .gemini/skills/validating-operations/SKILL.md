---
name: validating-operations
description: The test gate for any new or changed operation, tool, chat rule, prompt or model. Every offered tool needs a scenario, and every model must pass it 15 times with rollback. Use before finishing a change to src/mcp.rs, src/ops.rs, agent.rs, guard.rs, models.rs, or when adding or updating a model.
---

# Validating operations

An operation is done when every model on offer can do it every time.

## The gate

| Changed | Run | Pass means |
| --- | --- | --- |
| one operation or tool | `scripts/eval-models.sh -n 15 -o <scenarios> all` | 15 of 15 on every model |
| the prompt, `guard.rs`, `agent.rs` | `scripts/eval-models.sh -n 15 all` | every scenario, every model |
| a model added or replaced | `scripts/eval-models.sh -n 15 <id>` | every scenario |
| before a release | `scripts/eval-models.sh -n 15 all` | every scenario, every model |

Work up to it: `-n 1` to find faults, `-n 3` to confirm a fix, `-n 15` to finish.

```mermaid
flowchart LR
    s[Add scenario] --> r1[-n 1] --> f{Fails?}
    f -->|yes| g[Fix in the app] --> r1
    f -->|no| r15[-n 15, all models] --> d{All pass?}
    d -->|no| g
    d -->|yes| done[Done]
```

## Adding an operation

1. Add the tool to `OFFERED` in `app/src-tauri/src/guard.rs`.
2. Add a `Scenario` in `app/src-tauri/tests/agent_evals.rs` with its name in
   `covers`. `cargo test` fails for a tool with no scenario.
3. Add to `tests/evals/panel.html` whatever the scenario acts on.
4. If it changes a value, return `__undo` so `bc_revert` can restore it.
5. Add its wording to `required()` in `guard.rs`, so a model that only talks
   about the task is told to do it.

## A scenario checks the page

| Do | Do not |
| --- | --- |
| read the page to see what happened | trust what the model said |
| start from a known page | depend on an earlier scenario |
| ask the way a person would | name the tool in the request |

Each run is rolled back with `bc_revert`. A rollback that fails fails the run.

## When a model fails

| Do | Do not |
| --- | --- |
| read the calls with `EVAL_TRACE=1` | guess from the answer |
| fix it in code: fill in the argument, refuse the call, do the read | add another sentence to the prompt and hope |
| remove a model that still cannot pass | keep it with a warning label |
| fix a scenario only when it is unfair to every model | loosen a check to get a pass |

No model row in the app claims more than another, so none may fail.

## Models on this machine

Keep every catalog model's file in the app's `models` folder for testing. Do not
delete them after a run.
