//! Walks every control panel route and writes a feature inventory.
//!
//! This is the "be exhaustive" half of the docs: it visits each page in the map,
//! records what the page offers (actions, fields, their options), and marks the
//! page honestly. What it cannot do is the one thing a driver cannot fake, an
//! action that needs a human at the keyboard, so those pages say so.

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::{Value, json};

use crate::error::Result;
use crate::paths;
use crate::ops::AdminOps;
use crate::session;

/// What the inventory says about one page.
#[derive(Clone, Copy, PartialEq)]
enum Status {
    /// The page loads and its controls resolve: the driver can act here.
    Supported,
    /// Reachable, but something needs work before an agent can finish a task.
    Wip,
    /// Known from the map or the docs, not exercised here.
    Todo,
}

impl Status {
    fn tag(self) -> &'static str {
        match self {
            Status::Supported => "[Supported]",
            Status::Wip => "[WIP]",
            Status::Todo => "[Todo]",
        }
    }
}

pub fn build(
    ops: &mut AdminOps,
    out_dir: &Path,
    retry: bool,
    only: Option<&str>,
    as_role: Option<&str>,
) -> Result<Value> {
    let map: Value = serde_json::from_str(&std::fs::read_to_string("knowledge/navmap.json").unwrap_or_default())
        .or_else(|_| serde_json::from_str(include_str!("../knowledge/navmap.json")))
        .unwrap_or_else(|_| json!({ "sections": [] }));
    // A role gets its own tree: the same routes at another permission level are
    // a different answer, and diffing two of them is the point.
    let features_dir = match as_role {
        Some(role) => out_dir.join("features").join("roles").join(slug(role)),
        None => out_dir.join("features"),
    };
    std::fs::create_dir_all(&features_dir)?;
    // A retry keeps everything that already works and only revisits the rest,
    // so iterating on the last few pages costs minutes instead of a full sweep.
    let previous: Option<Value> = if retry || only.is_some() {
        std::fs::read_to_string(features_dir.join("_inventory.json"))
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
    } else {
        None
    };
    let mut sections_out: BTreeMap<String, (String, Vec<Value>)> = BTreeMap::new();
    let mut pages_total = 0;
    let mut supported = 0;
    let updated = session::iso_now().chars().take(10).collect::<String>();

    for section in map.get("sections").and_then(Value::as_array).cloned().unwrap_or_default() {
        let name = section.get("name").and_then(Value::as_str).unwrap_or("Other").to_string();
        let mut pages = Vec::new();
        // The section landing page is how an embedded app page is reached.
        let landing = section
            .get("pages")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|p| p.get("path").and_then(Value::as_str))
            .find(|p| !p.contains("/microapps/"))
            .map(str::to_string);
        for page in section.get("pages").and_then(Value::as_array).cloned().unwrap_or_default() {
            let path = page.get("path").and_then(Value::as_str).unwrap_or("").to_string();
            let label = page.get("name").and_then(Value::as_str).unwrap_or("").to_string();
            if path.is_empty() {
                continue;
            }
            // A route this run is not inspecting still belongs in the document:
            // carry its previous entry through instead of dropping it.
            if let Some(only) = only.filter(|o| !path.contains(o)) {
                let _ = only;
                if let Some(done) = previous.as_ref().and_then(|p| find_page(p, &path)) {
                    pages_total += 1;
                    if done.get("status").and_then(Value::as_str) == Some("[Supported]") {
                        supported += 1;
                    }
                    pages.push(done);
                }
                continue;
            }
            // --only rewrites one route and keeps the rest as they were; --retry
            // keeps whatever already worked and revisits the tail. The routes
            // --only selects are always inspected again.
            let keep = previous.as_ref().and_then(|p| find_page(p, &path)).filter(|done| {
                if only.is_some() {
                    false
                } else {
                    done.get("status").and_then(Value::as_str) == Some("[Supported]")
                }
            });
            if let Some(done) = keep {
                pages_total += 1;
                if done.get("status").and_then(Value::as_str) == Some("[Supported]") {
                    supported += 1;
                }
                pages.push(done);
                continue;
            }
            pages_total += 1;
            eprint!("{pages_total:>3} {path} ... ");
            let (status, mut entry) = inspect(ops, &label, &path, landing.as_deref());
            let image = capture(ops, &features_dir, &name, &path, &status);
            if let Some(obj) = entry.as_object_mut() {
                obj.insert("image".into(), json!(image));
                obj.insert("updated".into(), json!(updated));
            }
            eprintln!("{}", status.tag());
            if std::env::var("BC_INV_DEBUG").is_ok() {
                eprintln!("{}", serde_json::to_string_pretty(&entry).unwrap_or_default());
            }
            if status == Status::Supported {
                supported += 1;
            }
            if let Some(obj) = entry.as_object_mut() {
                obj.insert("status".into(), json!(status.tag()));
            }
            pages.push(entry);
        }
        if !pages.is_empty() {
            sections_out.insert(name.clone(), (section_name(section.get("name")), pages));
        }
    }

    // One markdown file per section plus the machine record.
    let mut record = Vec::new();
    for (key, (name, pages)) in &sections_out {
        let md = render_section(name, pages, &updated);
        let file = features_dir.join(format!("{}.md", slug(key)));
        std::fs::write(&file, md)?;
        record.push(json!({ "section": name, "file": file.to_string_lossy(), "pages": pages }));
    }
    let index = render_index(&sections_out, pages_total, supported, as_role);
    std::fs::write(features_dir.join("README.md"), index)?;
    std::fs::write(
        features_dir.join("_inventory.json"),
        serde_json::to_string_pretty(&json!({
            "generatedAt": session::iso_now(),
            "pages": pages_total,
            "supported": supported,
            "sections": record,
        }))
        .unwrap_or_default(),
    )?;
    Ok(json!({
        "pages": pages_total,
        "supported": supported,
        "sections": sections_out.len(),
        "out": out_dir.display().to_string(),
    }))
}

/// Visit one route and record what is on it.
///
/// Some pages cannot be reached directly: an embedded app renders empty unless
/// the shell around it loaded first, so the fallback is the section landing page
/// and a click on the link that opens it.
fn inspect(ops: &mut AdminOps, label: &str, path: &str, landing: Option<&str>) -> (Status, Value) {
    if path.starts_with("/manage/app/") {
        return (
            Status::Todo,
            json!({
                "name": label, "title": label, "path": path, "actions": [], "fields": [],
                "notes": ["third-party app page: installed and managed by the app, not a control panel screen"],
            }),
        );
    }
    match ops.goto(path) {
        Ok(_) => {
            let described = describe(ops, label, path);
            if described.0 != Status::Todo || landing.is_none() {
                return described;
            }
        }
        Err(err) => {
            return (
                Status::Todo,
                json!({
                    "name": label, "title": label, "path": path, "actions": [], "fields": [],
                    "notes": [format!("did not load: {err}")],
                }),
            );
        }
    }
    if let Some(landing) = landing.filter(|_| path.contains("/microapps/")) {
        // Drop any query or fragment first: the route slug is the last path
        // segment, and links on the landing page may omit the query entirely.
        let path_only = path.split(['?', '#']).next().unwrap_or(path);
        let slug = path_only.rsplit('/').next().unwrap_or_default();
        let selector = format!("a[href*=\"{slug}\"]");
        if ops.goto(landing).is_ok() && ops.click(None, Some(&selector), None).is_ok() {
            let described = describe(ops, label, path);
            if described.0 != Status::Todo {
                let mut entry = described.1;
                if let Some(obj) = entry.as_object_mut() {
                    obj.insert("via".into(), json!(landing));
                }
                return (described.0, entry);
            }
        }
    }
    (
        Status::Todo,
        json!({
            "name": label, "title": label, "path": path, "actions": [], "fields": [], "notes": ["page did not load"],
        }),
    )
}

/// Read a page that is already on screen.
/// Known canonical addresses: a route can land on a child or settings path
/// and still be that same page. Unrelated redirects (a denied route landing
/// on the dashboard) are not aliases.
fn canonical_landing(requested: &str, landed: &str) -> bool {
    const ALIASES: &[(&str, &str)] = &[
        ("/manage/products/shared-product-options", "/manage/products/shared-product-options/variant"),
        ("/manage/microapps/store-profile-ui", "/manage/settings/store-profile"),
        ("/manage/analytics/insights", "/manage/analytics/insights-purchase"),
    ];
    let want = requested.trim_end_matches('/');
    let got = landed.trim_end_matches('/');
    want == got
        || ALIASES
            .iter()
            .any(|(from, to)| *from == want && *to == got)
}

fn describe(ops: &mut AdminOps, label: &str, path: &str) -> (Status, Value) {
    let path = paths::clean(path);
    let mut entry = json!({
        "name": label,
        "path": path,
        "title": "",
        "actions": [],
        "fields": [],
        "tables": 0,
        "notes": [],
    });
    let mut page = match ops.page("elements", 600, 800) {
        Ok(page) => page,
        Err(err) => {
            entry["notes"] = json!([format!("scan failed: {err}")]);
            return (Status::Todo, entry);
        }
    };
    let url = page.get("url").and_then(Value::as_str).unwrap_or("");
    let title = page
        .get("headings")
        .and_then(Value::as_array)
        .and_then(|h| h.first())
        .and_then(|h| h.get("text"))
        .and_then(Value::as_str)
        .unwrap_or(label)
        .to_string();
    entry["title"] = json!(title);
    entry["url"] = json!(url.split(['?', '#']).next().unwrap_or(url));

    // A route that lands on the login page is not a feature we can drive.
    if !url.contains("/manage") && !url.contains("/admin") {
        entry["notes"] = json!([format!("redirected to {url}")]);
        return (Status::Todo, entry);
    }
    // A denied route redirects to the dashboard (or another screen). Do not
    // record those controls as if they belonged to the requested route.
    let landed_path = url.split(['?', '#']).next().unwrap_or(url);
    let landed_path = landed_path
        .split("://")
        .nth(1)
        .and_then(|r| r.find('/').map(|i| &r[i..]))
        .unwrap_or(landed_path);
    let requested_path = path.split(['?', '#']).next().unwrap_or(&path);
    if !canonical_landing(requested_path, landed_path) {
        entry["notes"] = json!([format!("landed on {url} instead of {path}")]);
        return (Status::Todo, entry);
    }

    let mut actions: Vec<String> = Vec::new();
    let mut fields: Vec<Value> = Vec::new();
    let mut notes: Vec<String> = Vec::new();
    let mut needs_human = false;
    let mut table_links = 0;
    let mut unnamed = 0;
    if std::env::var("BC_INV_DEBUG").is_ok() {
        let total = page.get("elements").and_then(Value::as_array).map(|a| a.len()).unwrap_or(0);
        let shell = page
            .get("elements")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter(|e| e.get("f").and_then(Value::as_u64) == Some(0)).count())
            .unwrap_or(0);
        eprintln!("    elements={total} shell={shell} url={url}");
    }
    collect_elements(&page, &mut actions, &mut fields, &mut table_links, &mut unnamed);
    // A slow content frame can land after the first read; look once more and
    // use the complete later snapshot before deciding the page is empty.
    if actions.is_empty() && fields.is_empty() {
        crate::browser::sleep(900);
        if let Ok(again) = ops.page("elements", 600, 0) {
            actions.clear();
            fields.clear();
            table_links = 0;
            unnamed = 0;
            collect_elements(&again, &mut actions, &mut fields, &mut table_links, &mut unnamed);
            page = again;
            if !actions.is_empty() || !fields.is_empty() {
                notes.push("controls appeared on a second read".to_string());
            }
        }
    }
    // Some screens render their controls lazily, below the fold.
    if actions.is_empty() && fields.is_empty()
        && ops.scroll("bottom", None).is_ok()
        && let Ok(again) = ops.page("elements", 600, 0)
    {
        actions.clear();
        fields.clear();
        table_links = 0;
        unnamed = 0;
        collect_elements(&again, &mut actions, &mut fields, &mut table_links, &mut unnamed);
        page = again;
        if !actions.is_empty() || !fields.is_empty() {
            notes.push("controls appear after scrolling".to_string());
        }
    }
    // Cross-origin frames and pagination come from the latest snapshot too.
    if let Some(title) = page
        .get("headings")
        .and_then(Value::as_array)
        .and_then(|h| h.first())
        .and_then(|h| h.get("text"))
        .and_then(Value::as_str)
    {
        entry["title"] = json!(title);
    }
    if let Some(frames) = page.get("frames").and_then(Value::as_array) {
        let foreign = frames
            .iter()
            .filter(|f| f.get("depth").and_then(Value::as_u64).unwrap_or(0) > 0)
            .filter(|f| {
                let u = f.get("url").and_then(Value::as_str).unwrap_or("");
                !u.contains("mybigcommerce.com") && !u.is_empty() && !u.starts_with("about:")
            })
            .count();
        if foreign > 0 {
            needs_human = true;
            notes.push(format!("{foreign} cross-origin frame(s)"));
        }
    }
    // How many rows the list holds right now, which is half of a variation.
    if let Ok(rows) = ops.browser_rows()
        && rows > 0 {
            entry["rows"] = json!(rows);
        }
    // Column headers are the other half of a list's shape. Older screens use a
    // plain table, newer ones a grid with role-based headers.
    for selector in ["table thead th", "table tr:first-child th", "[role=\"columnheader\"]"] {
        if let Ok(columns) = ops.browser_texts(selector, 40) {
            let columns = dedupe(columns);
            if !columns.is_empty() {
                entry["columns"] = json!(columns);
                break;
            }
        }
    }
    // A list pages when it offers a way back as well as forward: a lone "Next"
    // is the button of a wizard, not a pager.
    let labels = actions_snapshot_actions(&page);
    let forward: Vec<String> = labels
        .iter()
        .filter(|a| matches!(a.as_str(), "Next" | "Next page" | "»"))
        .cloned()
        .collect();
    let backward = labels
        .iter()
        .any(|a| matches!(a.as_str(), "Previous" | "Prev" | "«"));
    if !forward.is_empty() && backward {
        entry["pagination"] = json!(forward);
    }
    if table_links > 0 {
        notes.push(format!("{table_links} links inside table rows"));
    }
    let actions_sorted = dedupe(actions);
    let fields_deduped = dedupe_values(fields);
    // An estimate of the input space: the product of the choices each field
    // offers. It is a size, not a checklist, and the docs say so.
    let space: u64 = fields_deduped
        .iter()
        .fold(1u64, |acc, f| {
            let opts = f.get("options").and_then(Value::as_array).map(|a| a.len()).unwrap_or(0);
            let factor = if opts > 1 { opts as u64 } else { 2 };
            acc.saturating_mul(factor)
        })
        .min(1_000_000);
    if !fields_deduped.is_empty() {
        entry["optionSpace"] = json!(space);
    }
    entry["actions"] = json!(actions_sorted);
    entry["fields"] = json!(fields_deduped);
    entry["notes"] = json!(notes);

    // A third-party app install page is not a control panel feature we drive.
    if path.starts_with("/manage/app/") {
        notes.push("third-party app page: installed and managed by the app".to_string());
        entry["notes"] = json!(notes);
        return (Status::Todo, entry);
    }
    if unnamed > 0 && actions_sorted.is_empty() && entry["fields"].as_array().map(|f| f.is_empty()).unwrap_or(true) {
        notes.push(format!("{unnamed} controls with no accessible name, reachable by ref only"));
        entry["notes"] = json!(notes.clone());
        if !needs_human {
            entry["notes"] = json!(notes);
            return (Status::Supported, entry);
        }
    }
    let status = if needs_human {
        Status::Wip
    } else if actions_sorted.is_empty() && entry["fields"].as_array().map(|f| f.is_empty()).unwrap_or(true) {
        notes.push("no controls resolved: the page may be an empty list or image-only".to_string());
        entry["notes"] = json!(notes);
        Status::Todo
    } else {
        Status::Supported
    };
    (status, entry)
}

/// Read one scan snapshot into the action, field and count lists.
fn collect_elements(
    page: &Value,
    actions: &mut Vec<String>,
    fields: &mut Vec<Value>,
    table_links: &mut usize,
    unnamed: &mut usize,
) {
    for e in page.get("elements").and_then(Value::as_array).cloned().unwrap_or_default() {
        // Shell chrome is the same on every page; record the frame, not this.
        if e.get("f").and_then(Value::as_u64) == Some(0) {
            continue;
        }
        let role = e.get("role").and_then(Value::as_str).unwrap_or("");
        let name = e.get("name").and_then(Value::as_str).unwrap_or("").trim().to_string();
        let input_type = e.get("inputType").and_then(Value::as_str).unwrap_or("");
        match role {
            "button" | "link" | "menuitem" | "tab" => {
                if name.is_empty() {
                    // Icon-only controls still work by ref: count them, so a
                    // page of them is not mistaken for an empty page.
                    *unnamed += 1;
                    continue;
                }
                if name.len() > 80 {
                    continue;
                }
                // A link inside a data row is a record, not an action. Buttons
                // stay: plenty of screens lay their toolbar out in a table.
                if role == "link" && e.get("inTable").and_then(Value::as_bool) == Some(true) {
                    *table_links += 1;
                    continue;
                }
                if !actions.contains(&name) && actions.len() < 60 {
                    actions.push(name);
                }
            }
            "textbox" | "checkbox" | "radio" | "combobox" | "switch" => {
                let options: Vec<String> = e
                    .get("options")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(|o| o.get("text").and_then(Value::as_str))
                            .map(str::to_string)
                            .collect()
                    })
                    .unwrap_or_default();
                fields.push(json!({
                    "role": role,
                    "name": name,
                    "type": if input_type.is_empty() { role } else { input_type },
                    "required": e.get("state").and_then(Value::as_array)
                        .map(|a| a.iter().any(|s| s == "required")).unwrap_or(false),
                    "options": options,
                }));
            }
            _ => {}
        }
    }
}

fn capture(ops: &mut AdminOps, out_dir: &Path, section: &str, path: &str, status: &Status) -> Option<String> {
    // A page the crawl could not confirm has nothing worth a picture.
    if *status == Status::Todo {
        return None;
    }
    let name = format!("{}.jpg", slug(path.trim_start_matches("/manage/").trim_matches('/')));
    let dir = out_dir.join("images").join(slug(section));
    let file = dir.join(&name);
    ops.screenshot_jpeg_to(&file, 60).ok()?;
    Some(format!(
        "images/{}/{}",
        slug(section),
        name
    ))
}

/// Action labels from a scan, for the pagination check.
fn actions_snapshot_actions(page: &Value) -> Vec<String> {
    page.get("elements")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|e| e.get("f").and_then(Value::as_u64) != Some(0))
        .filter(|e| {
            matches!(
                e.get("role").and_then(Value::as_str),
                Some("button") | Some("link")
            )
        })
        .filter_map(|e| e.get("name").and_then(Value::as_str).map(|n| n.trim().to_string()))
        .collect()
}

/// The previous run's entry for one route, if it had one.
fn find_page(previous: &Value, path: &str) -> Option<Value> {
    previous
        .get("sections")
        .and_then(Value::as_array)?
        .iter()
        .flat_map(|s| s.get("pages").and_then(Value::as_array).cloned().unwrap_or_default())
        .find(|p| p.get("path").and_then(Value::as_str) == Some(path))
}

fn section_name(raw: Option<&Value>) -> String {
    raw.and_then(Value::as_str).unwrap_or("Other").to_string()
}

fn render_section(name: &str, pages: &[Value], updated: &str) -> String {
    let supported = pages.iter().filter(|p| p["status"] == "[Supported]").count();
    let mut out = format!(
        "# {name}\n\n{} pages, {} supported by the MCP driver. Updated {updated}.\n\nStatus legend is in [README.md](README.md).\n",
        pages.len(),
        supported
    );
    for p in pages {
        let title = p.get("title").and_then(Value::as_str).unwrap_or("");
        let status = p.get("status").and_then(Value::as_str).unwrap_or("");
        let path = p.get("path").and_then(Value::as_str).unwrap_or("");
        let date = p.get("updated").and_then(Value::as_str).unwrap_or("");
        out.push_str(&format!("\n## {title} {status}\n\n`{path}` - updated {date}\n"));
        if let Some(image) = p.get("image").and_then(Value::as_str) {
            let alt = title.replace('[', "(").replace(']', ")");
            out.push_str(&format!("\n![{alt}]({image})\n"));
        }
        if let Some(actions) = p.get("actions").and_then(Value::as_array)
            && !actions.is_empty() {
                let list: Vec<&str> = actions.iter().filter_map(Value::as_str).collect();
                out.push_str(&format!("\nActions: {}.\n", list.join(", ")));
            }
        if let Some(columns) = p.get("columns").and_then(Value::as_array) {
            let list: Vec<&str> = columns.iter().filter_map(Value::as_str).collect();
            if !list.is_empty() {
                out.push_str(&format!("\nColumns: {}.\n", list.join(", ")));
            }
        }
        if let Some(rows) = p.get("rows").and_then(Value::as_u64) {
            out.push_str(&format!("\nRows on screen: {rows}.\n"));
        }
        if let Some(pager) = p.get("pagination").and_then(Value::as_array) {
            let list: Vec<&str> = pager.iter().filter_map(Value::as_str).collect();
            out.push_str(&format!("\nPages: paged ({}).\n", list.join(", ")));
        }
        if let Some(space) = p.get("optionSpace").and_then(Value::as_u64)
            && space > 1 {
                out.push_str(&format!("\nOption space: about {space} field combinations (estimate).\n"));
            }
        if let Some(fields) = p.get("fields").and_then(Value::as_array) {
            for f in fields {
                let name = f.get("name").and_then(Value::as_str).unwrap_or("");
                let kind = f.get("type").and_then(Value::as_str).unwrap_or("");
                let required = f.get("required").and_then(Value::as_bool).unwrap_or(false);
                let options = f.get("options").and_then(Value::as_array);
                let opt_note = match options {
                    Some(opts) if !opts.is_empty() => format!(
                        ", options: {}",
                        opts.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ")
                    ),
                    _ => String::new(),
                };
                out.push_str(&format!(
                    "\n- field `{name}` ({kind}{}{opt_note})",
                    if required { ", required" } else { "" }
                ));
            }
            if !fields.is_empty() {
                out.push('\n');
            }
        }
        if let Some(notes) = p.get("notes").and_then(Value::as_array) {
            let list: Vec<&str> = notes.iter().filter_map(Value::as_str).collect();
            if !list.is_empty() {
                out.push_str(&format!("\nNotes: {}.\n", list.join("; ")));
            }
        }
    }
    out
}

fn render_index(
    sections: &BTreeMap<String, (String, Vec<Value>)>,
    pages: usize,
    supported: usize,
    as_role: Option<&str>,
) -> String {
    let heading = match as_role {
        Some(role) => format!(
            "# Control panel features as {role}\n\nThe same inventory, taken while signed in as {role}. The route list is the same for every role, so compare status tags and notes with the administrator inventory: a page that is `[Todo]` here and `[Supported]` there needs a permission check, not a missing feature.\n\n"
        ),
        None => String::new(),
    };
    let mut out = heading;
    let operations_link = if as_role.is_some() {
        "../../../operations/README.md"
    } else {
        "../operations/README.md"
    };
    out.push_str(&format!(
        "# Control panel features\n\nEvery page in the control panel map, what it offers, and whether the MCP driver can act on it.\n\n## Status\n\n| Tag | Meaning |\n| --- | --- |\n| `[Supported]` | The page loads and its controls resolve, so the driver can operate it today, file uploads included. |\n| `[WIP]` | Reachable, but a cross-origin frame or another hard block stops a full task. |\n| `[Todo]` | Not driveable: a third-party app page installed by its vendor, or a page with nothing to resolve. |\n\nA tag describes the driver, not the platform: `[Supported]` means an agent can see and press the controls, including file inputs and embedded app pages reached through their section. It does not mean every workflow on the page has a documented recipe yet; [../operations/]({operations_link}) is where those live.\n\n"
    ));
    out.push_str(&format!("{} pages, {} `[Supported]`.\n\n## Sections\n", pages, supported));
    for (name, pages) in sections.values() {
        let file = slug(name);
        let supported = pages.iter().filter(|p| p["status"] == "[Supported]").count();
        out.push_str(&format!(
            "- [{name}]({file}.md) - {} pages, {} supported\n",
            pages.len(),
            supported
        ));
    }
    out.push_str("\nGenerated by `bigcommerce-manager inventory`. Re-run it after a crawl when the platform ships new pages.\n");
    out
}

fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').to_string()
}

fn dedupe(mut items: Vec<String>) -> Vec<String> {
    items.dedup();
    items
}

fn dedupe_values(items: Vec<Value>) -> Vec<Value> {
    let mut seen = std::collections::HashSet::new();
    items
        .into_iter()
        .filter(|v| {
            let key = format!(
                "{}|{}|{}",
                v.get("name").and_then(Value::as_str).unwrap_or(""),
                v.get("role").and_then(Value::as_str).unwrap_or(""),
                v.get("type").and_then(Value::as_str).unwrap_or("")
            );
            seen.insert(key)
        })
        .collect()
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs_are_file_names() {
        assert_eq!(slug("Analytics NEW"), "analytics-new");
        assert_eq!(slug("B2B"), "b2b");
        assert_eq!(slug("  Products  "), "products");
    }

    #[test]
    fn duplicate_fields_collapse_to_one_row() {
        let rows = vec![
            json!({ "name": "SKU", "role": "textbox", "type": "text" }),
            json!({ "name": "SKU", "role": "textbox", "type": "text" }),
            json!({ "name": "Brand", "role": "combobox", "type": "select-one" }),
        ];
        assert_eq!(dedupe_values(rows).len(), 2);
    }

    #[test]
    fn a_section_lists_its_pages_with_their_tag() {
        let pages = vec![json!({
            "name": "Add product", "title": "Add product", "path": "/manage/products/add",
            "status": "[Supported]", "actions": ["Save", "Cancel"],
            "fields": [{ "name": "Product Name *", "type": "text", "required": true }],
            "notes": [],
        })];
        let md = render_section("Products", &pages, "2026-12-16");
        assert!(md.contains("## Add product [Supported]"));
        assert!(md.contains("`/manage/products/add`"));
        assert!(md.contains("Actions: Save, Cancel."));
        assert!(md.contains("field `Product Name *` (text, required)"));
    }
}
