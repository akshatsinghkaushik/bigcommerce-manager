# 0005. Values and page moves can be put back. A click cannot.

Date: 2026-12-22
Status: accepted

## Context

The request was to make every action the manager takes reversible. The manager
does not know what an action means on the store. It types, clicks and reads a
page the way a person does. A click may tick a box, save a form, send an email
or delete a product, and nothing on the page tells the manager which one it
was before it happens.

Three ways to cover more were considered. Undoing a click by clicking the same
place again is wrong as often as it is right. Restoring every field on the page
to a snapshot taken before the click works for a Clear or Reset button and for
nothing that was saved. Calling the store's own API to undo a saved change
needs a second implementation of every operation, with credentials the manager
does not have, and it would act outside the audit trail the project is built
around.

## Decision

Each action that changes a value on the page records what it replaced. That
covers text typed into a field, a checkbox or radio, a group of checkboxes, a
select choice, and the page the run was on before a move to another page.

One tool, `bc_revert`, reads that record and puts the value back. A revert is
recorded like any other action, with what it replaced, so it can be reverted in
turn. That applies the original action again. Only the newest action in a chain
of reverts is accepted, so two lines of reverts cannot grow side by side.

A click, a key press and a file upload record nothing to put back and say so.
The window and the tool's answer both say that the action may have saved, sent
or deleted something.

## Consequences

- A revert puts a value back on the page. It does not undo a change that was
  already saved. Typing and then pressing Enter can save, so the window warns
  on such an action.
- A revert finds the field again by its visible name, not by a ref. A ref is a
  position that expires when the page changes.
- When an action happened on another page, the revert goes back to that page
  first. That reloads the page, and whatever was typed on the current page and
  not saved is lost. The result says when that happened, and the window asks
  before it does.
- A field that has been renamed or removed on the page cannot be found, and the
  revert fails with `not_found`. It changes nothing.
- A revert uses the same in-page calls as the action it undoes, so it triggers
  the same page events. The page behaves as if the value had been typed.
