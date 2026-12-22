# Operations

Recipes: what to ask, and the calls it takes.

```mermaid
flowchart LR
    read[Read the page] --> act[Act on a ref or label] --> read
    act --> log[(audit log)] --> undo[bc_revert if needed]
```

## Read a list, and the calls behind it

> "Show me the first 20 products and tell me the shape of the table."

```text
bc_goto   { "path": "/manage/products" }
bc_page   { "mode": "elements", "max": 80 }
bc_query  { "selector": "table tbody tr", "limit": 20 }
```

Rows carry text, link and checkbox state.

![browse products](../media/browse-products.gif)

## Filter a list

> "Filter products to the ones with 'sample' in the name."

```text
bc_goto   { "path": "/manage/products" }
bc_page   { "mode": "elements" }
bc_type   { "text": "Filter by Keyword", "value": "sample" }
bc_click  { "text": "Filter" }
bc_query  { "selector": "table tbody tr" }
```

The click returns the requests it caused.

![filter products](../media/filter-products.gif)

## Open a create form without saving

> "Open the add product form and tell me every field it wants."

```text
bc_goto   { "path": "/manage/products/add" }
bc_page   { "mode": "elements", "max": 200 }
```

Fields come back with required state and select options.

![open the add product form](../media/open-add-product.gif)

## Fill a text field, verify it stuck

> "Put a name in the product name field."

```text
bc_page   { "mode": "elements" }
bc_type   { "text": "Product Name *", "value": "Canvas Tote" }
```

`bc_type` returns the value the field ended with. Empty means read the page again.

## Attach a file to an import

> "Attach this CSV to the product import."

```text
bc_goto   { "path": "/manage/products/import?step=1" }
bc_page   { "mode": "elements" }
bc_upload { "selector": "input[type=file]", "path": "/Users/you/exports/products.csv" }
```

A `C:\\fakepath\\<name>` value proves the file attached. Nothing is imported until
Continue is clicked.

## Change a select

> "Set the product type."

```text
bc_page   { "mode": "elements" }
bc_select { "ref": 2, "value": "Digital" }
```

## Wait for something instead of sleeping

> "Save and wait until the confirmation appears."

```text
bc_click  { "text": "Save" }
bc_wait   { "text": "Success", "timeoutMs": 15000 }
```

## Finish the run

> "Stop recording and give me the report."

```text
bc_session { "action": "stop" }
```

Returns the folder, both reports and the video.

## Set checkboxes, one or many

> "Tick 'Visible' and 'Featured' on the filter panel."

```text
bc_page        { "mode": "elements" }
bc_check       { "text": "Visible", "checked": true }
bc_check_many  { "on": ["Featured", "On sale"], "off": [] }
bc_page        { "mode": "elements" }
```

Leave `checked` out to switch the box. `bc_check_many` sets `on`, clears `off`
and reports labels it could not find. Both can be reverted.

## Turn the page of a list

> "Show me the second page of orders."

```text
bc_goto      { "path": "/manage/orders" }
bc_query     { "selector": "table tbody tr", "limit": 20 }
bc_next_page { "direction": "next" }
bc_query     { "selector": "table tbody tr", "limit": 20 }
```

`direction` is `next` or `prev`. Nothing to revert.

## Click a point when a dialog has no element

> "Dismiss the cookie notice."

For dialogs hidden in a closed shadow root: read the position from a screenshot.

```text
bc_screenshot  { "label": "dialog" }
bc_click_at    { "x": 912, "y": 388 }
```

Page pixels. A click cannot be reverted.

## Put an action back

> "Undo the filter you typed a moment ago."

```text
bc_session  { "action": "log" }
bc_revert  { "seq": 4 }
bc_page    { "mode": "elements" }
```

| Rule | |
| --- | --- |
| `seq` | the action's number in the run log |
| Reverts | text, checkbox, select, checkbox group, page move |
| A revert | is an action too, so it can be reverted |
| Only | the newest in a chain |
| Saved changes | are not undone |
| Other page | it is reopened, unsaved entries are lost |

Three refusals to expect:

| Answer | Meaning | Next step |
| --- | --- | --- |
| `not_revertible` | the action changed nothing that can be put back: a read, a click, a key press | undo it on the page |
| `not_the_newest` | the action was already put back, or applied again, by a later action | call `bc_revert` on the number it names |
| `action N is not in this run` | the number belongs to an earlier run | read the run's log again |

A put back changes what is on the page. It does not undo a change that was
already saved. When the action happened on another page, putting it back
reopens that page, and anything typed on the current page that was not saved is
lost. The result says so when it happens.

![put a typed filter back](../media/changelog/put-back-a-filter.gif)

## Rules that apply to every recipe

- Confirm with a human before a step that publishes, deletes, charges or emails.
- One action, one read. Do not chain two clicks from one scan.
- If a ref fails as `stale_ref`, read the page again. Do not hunt for the
  element by text as a workaround; the page has changed under you.
- A failed step is in the report either way. Leave it, do not hide it.
