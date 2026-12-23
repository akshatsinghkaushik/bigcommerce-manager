# Who can do what in the control panel

This file is the access-control reference the `bc_access` tool serves. It says
what each staff role can reach and change, so an agent can answer "would this
user be allowed to do this" before it drives the UI, and so it can tell a
permission problem apart from a click that missed.

Phase 1 covers the admin-level user. Role detail below is written from public
BigCommerce documentation and from observing what the control panel renders for
a given account; nothing here comes from internal BigCommerce source code.

## How access works

- Every staff account carries one role. The role decides which control panel
  sections load and which actions inside them are allowed.
- Roles are built from permission sets: an account role picks a set of
  permissions (products, orders, customers, storefront, marketing, analytics,
  settings and so on), each with its own level.
- The UI is the first gate. A missing permission usually means the section is not
  in the side navigation at all, or the page loads with its action buttons
  hidden or disabled. A denied action that does appear still fails at the server.
- API tokens and the control panel are separate doors into the same store.
  Holding an API token says nothing about what the person can do in the UI, and
  a UI role says nothing about token scopes. Do not infer one from the other.
- Store owner is not a grantable role: the owner account always has full access
  and cannot be locked out of the control panel by role editing.

## Roles

### Store owner

Full access to every section, including Users, billing, and store status. The
owner account cannot be deleted from the control panel by a non-owner.

### Administrator

Everything an owner has except actions that only the owner can complete
(primarily billing and transferring or closing the store). Can create and edit
staff accounts, roles, API accounts, and store settings.

### Custom roles

Named permission sets an administrator builds under Settings > Staff accounts >
User roles. A custom role with products: modify and orders: view gets a control
panel whose permission-gated sections are those and no others; pages that load
without any permissions (the Settings landing page and the app marketplace)
still load for every account. Two custom roles with the same name are still
different roles; match on the role id, not the label.

## Permission sets worth knowing

| Permission | Read | Modify |
| --- | --- | --- |
| Products | product and category lists, exports | create, edit, delete, bulk edit, imports |
| Orders | order list, order detail, shipments | update status, capture payments, refunds, create shipments |
| Customers | customer list and profiles | create, edit, delete, customer groups |
| Storefront | theme files, web pages, redirects | theme edits, publish, script manager |
| Marketing | promotions, coupons, banners | create and edit promotions and coupons |
| Analytics | reports and dashboards | - (read only by nature) |
| Settings | store profile, shipping, tax, payments | change store-wide configuration |
| Users | staff account list | invite, edit roles, deactivate accounts |

## What the agent should do with this

1. Before a write, check whether the signed-in account plausibly holds the
   permission. If the section is not in the navigation, say so instead of
   clicking around.
2. When an action fails, distinguish the two cases: an element that never
   appeared (permission or feature flag) versus an element that appeared and
   rejected the action (validation, server-side rule).
3. Never use this reference to plan around a permission the account does not
   have. Ask the human to act as an account that does.

## Measured, not assumed

Three levels were measured on a scratch store by driving the control panel as one
staff account with different permission sets. The full tables are
`docs/features/roles/matrix/`; this is the part worth carrying in the tool.

### The rule

**`Manage X` gates the page. `Create` / `Add X` gates the control that starts a
write on it. `Edit` and `Delete` gate the actions inside a record.**

Measured across products, orders, customers, brands, categories, users and pages:
a role with only `Manage Products` sees the product list and no `Add` button; the
button appears the moment `Create Products` is granted. Delete is the same shape:
a brand created with `Add Brands` is deleted only with `Delete Brands`.

### Consequences worth knowing before you drive the UI

- A page that loads does not mean an action is allowed. The Settings landing page
  and the app marketplace load with every permission off.
- A permission can have no visible effect at all. `Approve Selected` renders the
  same reviews page as `Manage Reviews`; the server enforces it. Approving the
  same page as a reviewer with fewer rights is the only way to see the difference,
  and that needs a record in the right state.
- The tax settings microapp loads for eight different settings permissions, so it
  is not evidence of any one of them.
- `Manage DNS Records` is on `manage.bigcommerce.com`, a different host from the
  store. The driver works inside the store domain, so it is out of scope rather
  than untested.

### Where a permission lives when its page is absent

Store logs, webhooks, form fields, data warehouses, the XML sitemap and single
click apps had no route on this store. That is a property of the store, not of
the permission, and the matrix records those names as unmeasurable there rather
than as inert.

## Evidence

Everything above is checkable in the UI: Settings > Staff accounts lists staff
and their roles, Settings > Staff accounts > User roles shows the permission
sets a role carries, and the side navigation of any signed-in account shows the
sections that account may load.
