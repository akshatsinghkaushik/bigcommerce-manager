---
name: driving-the-control-panel
description: How the driver sees and acts on the BigCommerce control panel, and what each error means. Use when a call fails with stale_ref, not_found or not_a_field, when a control is not in the page listing, when typing does not land, when a dialog cannot be clicked, or before adding a new tool that acts on a page.
---

# Driving the control panel

The panel is a shell with a same-origin `#content-iframe` for each section. The
side navigation lives in the top document; the page body lives in the frame.
`src/probe.js` walks that tree on every call and returns plain JSON; nothing
survives between calls.

## Reading

`bc_page` returns a `text fields:` line, then `ref role "name" [state]` lines.
The field line exists because a small model loses the one textbox it needs among
two hundred links; read it first.

The listing is capped at 200 elements by default and says `truncated` when it
hit the cap. Use `bc_query` for rows (`table tbody tr` is the stable selector;
element ids change when a list reloads) and `bc_read` for prose.

## Putting an action back

- **Only values and page moves.** `bc_revert` with `seq` from `bc_session log`
  puts back text, a checkbox, a select choice, a group of checkboxes, or the
  page before a move. A click, a key press and an upload answer `not_revertible`.
  Undo those on the page.
- **The newest action only.** After a revert, the original answers
  `not_the_newest` and names the revert to act on. Reverting that applies the
  original again.
- **It changes the page, not saved data.** A revert puts the old value back on
  screen. If Enter or a click saved the change, the saved value stays.
- **It may reopen a page.** When the action was on another page, the revert goes
  there first and unsaved entries on the current page are lost. The result
  carries `"reopened": true`.
- **A missing field fails with `not_found`** and changes nothing. The field is
  found again by its visible name, so a renamed field cannot be put back.

## Acting

- **Refs are pinned.** A ref belongs to the page `bc_page` scanned: its frame
  URLs, element count and text length. A navigation, an in-place re-render, or a
  ref restored from another run fails with `stale_ref`. That is the tool working:
  the same path would be a different element. Take a fresh `bc_page`.
- **Type by label.** `bc_type` with `text` set to the visible label is the
  reliable path; refs work too, because typing focuses the element in-page
  before inserting. `submit: true` presses Enter after typing.
- **Non-fields refuse.** `not_a_field` means the target is a button, link,
  select, disabled or read-only control, or a date/time picker. The message
  names the label to use; the element cannot take text and the refusal prevents
  text landing in whatever still holds focus.
- **Role names as selectors.** `selector: "textbox"` resolves only when exactly
  one element in the frame tree has that role. `several textbox elements: ...`
  names the candidates; choose one by label.
- **Focus in a shadow root.** The page reports a shadow host as the focused
  element. The probe drills to the real active element, so click-then-type on a
  component that renders its input in a shadow root still reaches the input.
- **Dialogs.** An open shadow root is walked. A closed one is not: the dialog
  shows in a screenshot and nowhere else. Read the button centre from
  `bc_screenshot` and call `bc_click_at`.
- **Uploads.** `bc_upload` resolves the file input through the frame tree and
  uses `DOM.setFileInputFiles`; it never submits a form by itself.

## Waiting

`bc_goto` waits for the requested path and accepts a settled redirect. `settle`
wants three quiet samples and treats a blank content frame as not ready: a
section that has mounted but not filled looks identical to an empty one. If a
read is unexpectedly empty, `bc_wait` for a selector or text before believing it.

## Adding a tool

1. The operation goes in `src/ops.rs` inside `trace()`, so it is audited and
   screenshotted like every other call.
2. Any in-page work goes in `src/probe.js` as a plain function; it is injected
   fresh for every call, so no state.
3. Register it in `src/mcp.rs` with a description that says when it refuses
   (`stale_ref`, `not_found`, `not_a_field`), because the model reads that text.
4. If it classifies controls, add a case to `tests/probe.test.mjs`. If it acts on
   a page, add it to `app/src-tauri/tests/features.rs` so it runs live.
