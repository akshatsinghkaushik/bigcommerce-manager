---
name: permission-matrix
description: Rebuild the route map, the feature inventory and the permission matrix when BigCommerce ships pages, sections or permissions. Use after a changelog entry, when the side navigation changes, when a new permission appears on the user form, or when someone asks what a role can do.
---

# Keeping the map, the inventory and the matrix current

Three artefacts describe the control panel, and they age at different speeds:

| Artefact | File | Ages when |
| --- | --- | --- |
| route map | `knowledge/navmap.json` | a section or sub-page appears or moves |
| feature inventory | `docs/features/` | any page's controls change |
| permission matrix | `docs/features/roles/matrix/` | a permission is added, or a page starts or stops respecting one |

The route map `knowledge/navmap.json` and `knowledge/access-control.md` are
embedded in the binary at build time, so rebuild with `cargo build --release`
after a crawl or an edit to `access-control.md`. The feature inventory and
permission matrix are stored under `docs/features/` and read from there; they
do not need a rebuild.

## The loop

1. **What changed upstream**

   ```bash
   bigcommerce-manager changelog
   ```

   New entries since `docs/features/_changelog.json`. A permission change or a
   new admin page is almost always announced here first.

2. **Did the navigation change**

   ```bash
   bigcommerce-manager crawl
   cargo build --release
   ```

   Then read `git diff knowledge/navmap.json`. A new section means a new
   inventory file; a moved path means the old matrix rows are stale.

3. **Did any page change** (run as the administrator)

   ```bash
   bigcommerce-manager inventory          # about 12 minutes, every route
   ```

   A page that flips `[Supported]` to `[Todo]` is either a platform change or a
   driver bug. Both are worth knowing before a user finds them.

4. **Did a permission change** (the matrix)

   First check the user form for new permission labels:

   ```bash
   BC_PROFILE=~/.local/share/bigcommerce-manager/profile \
     bigcommerce-manager page --mode elements --max 200
   # on /manage/settings/users/3/edit, every permission is a labelled checkbox
   ```

   Add any new label to `ALL_PERMISSIONS` in `scripts/permission-matrix.py`, and
   decide whether it deserves its own configuration.

   Then run the grid:

   ```bash
   python3 scripts/permission-matrix.py                       # every configuration
   python3 scripts/permission-matrix.py --only orders_modify   # one
   ```

   It leaves the test account on the `content_editor` set, which is the state
   the role documentation describes.

5. **Publish the result**

   ```bash
   python3 scripts/role-diff.py docs/features/_inventory.json \
     docs/features/roles/content-editor/_inventory.json
   ```

   Update `docs/features/roles/matrix/README.md` with the measured rows, and
   `docs/features/roles/content-editor.md` with the reachability table.

## Two directions, and you need both

The forward pass answers "which permission does this page need". It says nothing
about the other 120 permission labels, and a permission that gates a button
rather than a page looks inert from that side. So run the reverse pass too:

```bash
python3 scripts/permission-matrix.py --reverse              # every permission
python3 scripts/permission-matrix.py --reverse --only "Refund Orders"
python3 scripts/reverse-report.py > docs/features/roles/matrix/reverse.md
```

The reverse pass grants one permission, probes only the routes its name could
plausibly touch (`TARGETS` in the harness), and records what opened. Its two
useful outputs are the permissions that open a page and the permissions that open
nothing, because the second list is the work queue: those gate actions, and
proving an action needs a click that the page's own UI permits, which is a
different test from loading.

When the reverse list shows a permission that opens nothing the probe covers,
either the probe set is missing the page (add the route to `TARGETS`) or the
permission really is action-level (record that, do not guess).

## The rule the reverse pass found

**Manage gates the page; create, add, edit and delete gate actions inside it.**
Measured across products, orders, customers, brands, categories and users. A
reachability probe can never see a modify permission, so a long "opens nothing"
list is expected and is not evidence the permission is inert.

The action probe is what measures the modify half: keep the view configuration
and the view-plus-modify configuration, then diff the action lists the same page
offers under each (`scripts/action-report.py`). Watch out for navigation labels
in that diff; they appear because the side menu widened, not because the page
gained a control.

Two UI shapes need care. Open shadow roots are walked by the probe, but a closed
shadow root is not, and a modal that lives there will show in a screenshot and in
neither the DOM nor the marker refs: use `bc_click_at` with a point read from the
screenshot. And applying a permission set signs the test account out, so the order
is apply, then sign in, then act.

When a reverse row disagrees with the forward table, trust neither: re-run the
row. `Manage Customers` was once recorded as opening nothing while the forward
pass reached the customers page; the re-measure agreed with the forward pass.

## Rules that keep the numbers honest

- **Probe, never read back.** `bc_check` reports a state whether or not its
  click took, so the form is not evidence. Only a page loading (or refusing) as
  the account tells you what a permission gates.
- **A refused route answers on the same URL.** It returns `Not Found`, not a
  redirect, so reachability is judged by page content, never by URL.
- **One apply per configuration.** Set the whole permission set in a single
  `bc_check_many` call. A round trip per checkbox drifts as the grid
  re-renders, and half the boxes end up wrong.
- **Do not add a configuration you cannot explain.** Each one should answer a
  question someone would ask: can a read-only products user edit? can an orders
  user refund without capture?
- **Refs are pinned to the page.** Applying a permission set reloads the panel,
  and every ref taken before the apply now fails with `stale_ref`. That failure
  is the protection working: take a fresh `bc_page` instead of the pre-apply
  listing.
- **Restore the account afterwards.** The grid changes a real account's
  permissions. `--resume` skips a configuration that already has a result,
  including the curated one, so a partial run can leave the account on whatever
  ran last. Apply `--only content_editor` explicitly afterwards and verify by
  probing: products loads, orders and settings/users are refused.

## When a new permission appears

1. Add its exact label to `ALL_PERMISSIONS`.
2. If it gates a page, add that route to `ROUTES` with an area.
3. Add a configuration that grants only it, run `--only`, and compare against
   `none`. What became reachable is what it gates.
4. Record the finding in the matrix README, not just in the JSON.

## Cost

A configuration is about ten seconds of applying and a minute or two of probing.
The full grid is under half an hour. The inventory is the slow one at roughly
twelve minutes, and a role inventory is slower because refused pages wait.
