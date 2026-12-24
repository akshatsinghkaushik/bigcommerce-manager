---
name: code-review
description: Run the code review gate before every push, including tests, docs, changelog and agent-sync checks plus a CodeRabbit review of the outgoing changes, against every defect class CodeRabbit has already found in this repository. Use before every push, when fixing a CodeRabbit finding, and when a review thread is open.
---

# Code review

Every push is reviewed before it leaves the machine once the hooks are
installed. `scripts/code-review.sh` runs the gate, and `.githooks/pre-push`
runs that script on every push after `scripts/install-hooks.sh` has been run
once in the clone. A finding at minor or above stops the push.

## The gate

| Step | Command | Passes when |
| --- | --- | --- |
| 1. Change checks | `sh scripts/check-change.sh <base>` | docs, agent copies and the `[Unreleased]` changelog bullet are current |
| 2. Manager tests | `cargo test -- --test-threads=1`, `node --test tests/probe.test.mjs`, `node --test tests/scripts.test.mjs` | every test passes |
| 3. App logic | `(cd app/src-tauri && cargo test -- --test-threads=1)` | every test passes |
| 4. Window test | `(cd app && npx vite build && node --test tests/ui.test.mjs)` when `app/src`, `app/tests`, `app/public`, `app/index.html`, `app/vite.config.js` or `app/package*.json` changed | every test passes |
| 5. CodeRabbit | `coderabbit review --agent --gate minor --committed --base-commit <base>` | exit 0, no open finding at minor or above |
| 6. Review threads | `scripts/code-review.sh` checks `gh api graphql` for unresolved threads when a pull request is open | none unresolved on the open PR |

Run all of it with `scripts/code-review.sh [base [branch]]`; the hook passes
each pushed ref's remote base as `base` (or the default base for a new or
rebased branch) and its destination branch as `branch`. The gate fails if HEAD
moves while it runs. It requires a clean working tree so
it reviews the outgoing commits, not uncommitted edits. While a change is
still uncommitted, review it with `coderabbit review --agent --gate minor
--uncommitted --include-untracked` before committing.

| Rule | |
| --- | --- |
| Fix every finding at minor or above before pushing | re-run the gate after the fix; never push with a finding open |
| Never use `git push --no-verify` or `BCM_SKIP_REVIEW=1` | only the user can allow a bypass, in their own words in the session |
| A finding believed wrong is replied to on its thread with the reason | resolve the thread after the reply and before the push |
| A new class of finding gets a row below | and a path instruction in `.coderabbit.yaml` when it is a review rule |

## What the review checks

The rows are the defect classes from the whole-app review and the pull request
reviews. Walk the area you changed.

### Manager (`src/`)

| Check | Fails when |
| --- | --- |
| No replay of a mutating browser call | a reconnect, timeout or unknown outcome retries `click`, `type`, `select`, `check`, `upload`, and the write may happen twice |
| Refs and fingerprints are atomic | a ref list from one scan is read with a fingerprint from another; a fresh CLI scan cannot be used by the next CLI action |
| Refs stay pinned | a navigation or re-render still matches an old ref instead of `stale_ref` |
| Markers never move under an undo recipe | a scan recycles a marker an undo recipe still points at; an existing marker is replaced instead of reused |
| Shadow markers are indexed once per probe call | each control re-traverses the document, and the limit does not bound the work |
| Undo carries identity, not position | a recipe resolves a re-rendered field by index or value and writes into another field |
| Undo is verified after the write | `verify_after` accepts a value without checking the field is the one recorded |
| Reciprocal undo carries its page | reverting a revert reopens the page the original action started on, including `checked_many` |
| No page-change claim from truncated text | two pages with the same row count and first heading characters read as unchanged after Next |
| Frame and shadow offsets survive scroll | a scrolled frame reports element positions from before the scroll |
| Contenteditable and select values are validated | an edit lands in an unsupported control, or a select accepts a value it does not offer |
| Login status first still records | `bc_login status` opens the browser but skips recording for the next call |
| Every call is audited, failures included | network noise is recorded as page traffic, or an audit write failure is reported as success |
| Sequence numbers are reserved before a write | a mutating call records and acknowledges before its reservation exists |
| Reservation errors other than collisions stop | a missing or read-only run directory loops `create_new` forever |
| Action numbers are per turn | a CLI reservation and an app write interleave and the frontier drops an action |
| WebSocket startup is bounded | a stalled Chrome keeps the call waiting |
| 204 responses have audit rows | an empty response drops the row or the numbering |
| `bc_wait` deadline covers setup and cleanup | the RPC deadline is shorter than the requested tool timeout |
| Windows profile cleanup matches quoted arguments | a `--user-data-dir` with a space leaks the Chrome process |
| Inventory and role landing checks are allowlisted | a real canonical redirect (`shared-product-options`, `insights`) is reported denied, or an unrelated redirect is accepted |
| CLI and config errors are actionable | bad arguments or a broken config fail silently or print a stack |

### Desktop backend (`app/src-tauri/src/`)

| Check | Fails when |
| --- | --- |
| Blocking manager work is on the blocking pool | a synchronous wait (manager stop, subprocess, file tree) runs in an async command body |
| Chat id is captured before an async revert | a chat switch during `bc_revert` stores the revert in the wrong chat |
| Report finalization finishes before a restart kills the manager | a slow video encode is cut off before `report.md` and `report.html` are written |
| A timed-out stop is pending finalization, not a dead connection | the old manager is killed or the successor starts before the stop reply |
| The old manager stays on a failed stop | replacement reports success while the previous run is unfinished |
| Store switch navigates before saving | a failed navigation leaves the new address saved with the old browser |
| A failed store switch rolls back | the in-memory URL and browser state keep the new store after the failure |
| A dead MCP client is replaced | the next call reuses a broken process |
| Guard keeps contracted and typographic negations | `Don't press Return`, `Don’t press Return` still dispatch the key |
| Return and Enter normalize on both sides | `Press the Return key` with `combo: Enter` is refused |
| Confirmation matches whole words and fails closed | an unknown click proceeds, or a partial word counts as confirmation |
| A tool is only offered to a tool-capable model | a model without tools is selectable; an Ollama Cloud model with unknown tools stays enabled |
| Model requests are bounded and cancellable | a slow provider hangs the turn, or Stop leaves the request running |
| The cloud key never reaches the window | the key is returned, logged, or written with group/world read |
| Local-only options stay local | llama.cpp options are sent to Ollama or the cloud |
| Action attribution only takes this turn's writes | another manager's matching audit line is attached to the chat; internal `bc_query` steps and retried steps are dropped |
| Byte ranges validate both ends first | `bytes=10-xyz` is reported as unsatisfiable instead of falling back |
| Live tail skips a partial line without eating the next | a boundary newline advances past a complete record |
| Operations log locks are owned and atomic | a stale-lock cleanup deletes another process's fresh lock, a reader skips the lock, or compaction drops an appended record |
| Settings files are owner-only on Unix | a config or cloud key is written group/world readable |
| Update and model-start failures recover | a failed start leaves no Load model control; a release without a platform asset offers the release page |

### Window (`app/src/`)

| Check | Fails when |
| --- | --- |
| No DOM XSS | page or model text reaches `innerHTML` |
| State matches the Tauri command output | the mock transport returns a shape the real command does not |
| Controls stay connected to current state | a poll replaces the operation entry and the Log control edits a stale copy |
| Failed starts restore controls | Load model stays disabled after a failure |
| Polling preserves focus | a refresh steals focus from the focused control |
| Tabs, dialogs and keys are accessible | ARIA roles or keyboard handling are missing, or a touch target is under 24px |
| Theme tokens and status colours are kept | a new or changed control uses a hard-coded colour outside the dark theme |
| Public copy has no em or en dashes | headings, labels or metadata contain U+2014 or U+2013 |

### Scripts, hooks and CI

| Check | Fails when |
| --- | --- |
| Staged checks read the staged snapshot | the hook validates the working tree, not the index |
| Staged changelog compares against `HEAD:CHANGELOG.md` | an existing `[Unreleased]` bullet counts as new and a code-only commit passes |
| Generated paths keep filename boundaries | spaces or newlines split paths before `git add` |
| The generated skill banner names its source file | a skill copy claims editing `AGENTS.md` updates it |
| Cleanup runs on every failure and exit path | permissions are not restored when `apply` raises before the flag is set, a created record is left behind, or a timed-out sample session is not stopped |
| No wait is unbounded | a loop retries without a deadline |
| Verify scripts read buffered replies and check ports correctly | `select()` waits on an empty pipe while Python holds the reply; a port-in-use check is negated |
| CI jobs have timeouts | a job can hang for six hours |

### Docs and skills

| Check | Fails when |
| --- | --- |
| Commands run from the stated directory | `npm run tauri build` is listed from the repository root |
| Live store tests are serial | a live command omits `--test-threads=1` |
| Catalog and Ollama models are distinguished | a doc treats the catalog as every offered model |
| Defaults and env overrides agree | the default port is missing or an override is not named |
| Skill copies are regenerated | `sh scripts/sync-agents.sh --check` fails |
| One changelog entry per change | a change has no bullet, merges two changes, or shows something without its GIF |
