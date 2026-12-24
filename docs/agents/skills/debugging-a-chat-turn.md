---
name: debugging-a-chat-turn
description: Diagnose a chat turn that went wrong in the desktop app - wrong answer, repeated failing call, stopped early, or a tool that refused. Use when the model narrates work it did not do, loops on one call, reports a count it never read, or when a live agent test fails.
---

# Debugging a chat turn

The chat agent is `app/src-tauri/src/agent.rs`: model, tools, model again, until
it answers or uses its 12 steps. Every step is visible in the left pane and
replayed by the tests.

While a turn runs, the chat lists each action as it starts and ends, and the
Stop button ends the turn after the action in flight. The list stays under the
message afterwards. Each action keeps its number in the run, so a wrong value
can be put back from its entry with Revert instead of a new turn.

## Get the step list first

The failure is almost always visible in the sequence of tool calls, not in the
prose. Reproduce with the live test and read the printed steps:

```bash
cd app/src-tauri
BC_E2E=1 cargo test --release --test agent_loop the_model_completes_a_multi_step_action \
  -- --nocapture --test-threads=1
```

Each step prints tool, arguments, ok/failed and the response summary. Compare
what the model asked for against what the page listing in that same turn showed.

## The failure shapes, and what each one means

| Shape | Meaning |
| --- | --- |
| `stale_ref` after a click or goto | the model acted on refs from before a navigation. Not a bug: it must `bc_page` again. If it never does, the problem is the step, not the tool. |
| `not_a_field: "X" is a button` | it targeted the wrong element. The hint names the label path. If it repeats the ref, the repeat guard refuses the identical call. |
| `several textbox elements` | it asked for a role that is ambiguous. The error lists the labels; a model that cannot choose needs a clearer field line (see `driving-the-control-panel`). |
| `blocked: this exact call failed before` | the guard fired. It forgets on any success, and never blocks `bc_page`, so a turn that dead-ends here means the model is not changing its approach. |
| "I stopped after 12 steps" | the model never converged. Read the steps: usually a repeated action with slight variations. |
| A count or name it never queried | the answer is not grounded. This is the one to fix in the system prompt, not the tools. |

## Rules the prompt already carries

- Reads are not actions; if the user asked to act, reading does not satisfy it.
- Every number and name comes from a tool result in the turn, and the answer
  reports the last `bc_query` rows.
- After a failed call: `bc_page` again, then retry on fresh refs.
- Never answer with a question instead of reading the result.
- Confirm before publishing, deleting, charging or emailing.

If a turn fails one of these, fix the prompt line and re-run. Do not weaken the
test to match the model.

## The model

The default is Qwen2.5 7B Instruct Q4_K_M (`models/model.gguf`), and the catalog
in `models.rs` and the table in `docs/app.md` list the llama.cpp models,
including the 3B and 4B entries. Every one of them must pass the same 15-run
gate in `validating-operations.md`, so if a turn repeats a failing call or
reports a filter it never applied, fix the prompt or the guard rather than
treating it as a floor to raise. The original 3B Qwen was removed for that
habit; check the model panel says the model you meant to test (the setup row
judges the file by size) before blaming the prompt.

Ollama models are discovered separately from the catalog and are not part of
the `all` argument: identify the Ollama model in the app and run the gate with
its explicit `ollama-local:<name>` or `ollama-cloud:<name>` id. The live
`agent_loop` tests always call `ChatTarget::llama()` (the local llama.cpp
server on its default port 8081, overridden by `BCM_SERVER_PORT`), whatever
model the app panel has selected.
The live-test command above leaves the shell in `app/src-tauri`; return to the
repository root before running the gate command.

## What "fixed" looks like

- A new live test in `app/src-tauri/tests/agent_loop.rs` whose assertion would
  have failed before the change (name both products, forbid unfiltered rows).
- Three consecutive runs of that single test passing. A single pass has been a
  coincidence more than once.
- The full suite still green: `features`, the unit test for the guard, and the
  live turns, one test thread.
