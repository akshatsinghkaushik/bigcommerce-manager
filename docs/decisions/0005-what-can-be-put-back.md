# 0005. Values and page moves can be reverted. A click cannot

Date: 2026-12-22. Status: accepted.

**Problem:** every action should be reversible, but the manager does not know
what a click did: ticked a box, saved, emailed or deleted.

| Option | Rejected because |
| --- | --- |
| Click again to undo | wrong as often as right |
| Snapshot every field | cannot undo anything saved |
| Call the store API | a second implementation, outside the audit trail |

**Decision:** actions that change a value record what they replaced. `bc_revert`
restores it and is itself recorded, so it can be reverted. Clicks, key presses
and uploads record nothing and say so.

| Consequence | |
| --- | --- |
| Saved changes | stay saved. The window warns when Enter was pressed |
| Field found by | its visible name, never a ref |
| Action on another page | that page reloads and unsaved entries are lost. The window asks first |
| Renamed field | `not_found`, nothing changes |
| Chains | only the newest revert is accepted |
