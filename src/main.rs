//! Entry point. With no arguments it speaks MCP on stdio. With a subcommand it
//! is a small CLI over the same operations, which is how the control panel map
//! is crawled and how the driver is exercised by hand.

mod browser;
mod changelog;
mod config;
mod error;
mod inventory;
mod paths;
mod mcp;
mod ops;
mod probe;
mod session;

use std::collections::BTreeMap;

use serde_json::{Value, json};

use error::Result;
use ops::AdminOps;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match run(&args) {
        Ok(code) => code,
        Err(err) => {
            eprintln!("{err}");
            1
        }
    };
    std::process::exit(code);
}

fn run(args: &[String]) -> Result<i32> {
    match args.first().map(String::as_str) {
        None => serve(),
        Some("--help") | Some("-h") | Some("help") => {
            usage();
            Ok(0)
        }
        Some("setup") => setup(),
        Some(cmd) => cli(cmd, &args[1..]),
    }
}

fn serve() -> Result<i32> {
    let cfg = config::load()?;
    let ops = AdminOps::new(cfg)?;
    mcp::serve(ops)?;
    Ok(0)
}

fn usage() {
    println!(
        "bigcommerce-manager {}\n\n\
         With no arguments: MCP server on stdio, driving headless Chrome with a\n\
         persistent profile.\n\n\
         CLI:\n  \
         setup                     check Chrome and ffmpeg, install what is missing\n  \
         config [--store URL] [--profile DIR]   show or change settings\n  \
         login [open|done]         open a visible window to sign in once\n  \
         status                    where am I, browser, run\n  \
         open [--path P]           go to a control panel path\n  \
         goto <path>\n  \
         page [--mode full|elements|text] [--max N]\n  \
         read [--limit N]          page text\n  \
         click [ref] [--selector S] [--text T]\n  \
         type <value> [--ref N] [--selector S] [--text T] [--submit]\n  \
         upload <path> [--ref N] [--selector S] [--text T]   attach a file\n  \
         check [--ref N|--selector S|--text T] [--checked true|false]\n  \
         next [next|prev]          turn a paginated list\n  \
         select <value> [--ref N] [--selector S]\n  \
         key <combo>               Enter, Escape, Tab, Meta+a\n  \
         scroll [up|down|top|bottom] [--amount N]\n  \
         query <selector> [--limit N]\n  \
         find <text>\n  \
         shot [label]              screenshot into the run\n  \
         session [status|start|stop|log|list]\n  \
         revert <seq>              put back an earlier action of this run\n  \
         nav [query]               control panel map\n  \
         access [role]             role access matrix\n  \
         crawl                     rebuild knowledge/navmap.json from the side navigation\n  \
         inventory [--out docs] [--retry] [--only path-fragment] [--as role]\n  \
                                             --retry only revisits pages not yet supported\n  \
         changelog [--update]      what changed on docs.bigcommerce.com since last run\n",
        env!("CARGO_PKG_VERSION")
    );
}

/// One command that gets a fresh machine ready: check the browser, install the
/// video muxer if a package manager can, and print the config to paste.
fn setup() -> Result<i32> {
    let mut ready = true;
    match browser::chrome_executable() {
        Ok(path) => println!("chrome   ok      {}", path.display()),
        Err(_) => {
            ready = false;
            println!("chrome   missing install Google Chrome, or set BC_CHROME to a Chromium binary");
        }
    }
    match session::ffmpeg_path() {
        Some(path) => println!("ffmpeg   ok      {}", path.display()),
        None => {
            println!("ffmpeg   missing {}", session::ffmpeg_install_hint());
            let (done, tried) = install_ffmpeg();
            match (done, tried) {
                (true, cmd) => println!("         installed with: {cmd}"),
                (false, cmd) => println!("         could not install automatically; run: {cmd}"),
            }
        }
    }
    let cfg = config::load()?;
    if cfg.store_url.is_empty() {
        println!("\nnext     set your store:  bigcommerce-manager config --store https://store-abc.mybigcommerce.com");
    }
    println!("         sign in once:    bigcommerce-manager login open");
    let exe = std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_else(|_| "bigcommerce-manager".into());
    // Serialize the path so Windows backslashes are valid JSON in the snippet.
    let exe_json = serde_json::to_string(&exe).unwrap_or_else(|_| "\"bigcommerce-manager\"".to_string());
    println!(
        "\nMCP config for Claude Code, Cursor or OpenCode:\n\n  \"bigcommerce-admin\": {{ \"command\": {exe_json} }}\n"
    );
    Ok(if ready { 0 } else { 1 })
}

/// Try the platform's package manager, without prompting for a password.
fn install_ffmpeg() -> (bool, String) {
    let candidates: Vec<(&str, Vec<&str>)> = if cfg!(target_os = "macos") {
        vec![("brew", vec!["install", "ffmpeg"])]
    } else if cfg!(target_os = "windows") {
        vec![
            ("winget", vec!["install", "--id", "Gyan.FFmpeg", "-e", "--accept-source-agreements", "--accept-package-agreements"]),
            ("scoop", vec!["install", "ffmpeg"]),
        ]
    } else {
        vec![
            ("apt-get", vec!["install", "-y", "ffmpeg"]),
            ("dnf", vec!["install", "-y", "ffmpeg"]),
            ("pacman", vec!["-S", "--noconfirm", "ffmpeg"]),
        ]
    };
    for (tool, args) in candidates {
        if which(tool).is_none() {
            continue;
        }
        let shown = format!("{tool} {}", args.join(" "));
        // sudo -n: if it needs a password we say so instead of hanging.
        // brew and winget install into the user's space; the distro managers
        // need root, so they go through sudo -n and fail instead of prompting.
        let needs_root = !cfg!(any(target_os = "windows", target_os = "macos"));
        let status = if needs_root {
            std::process::Command::new("sudo").arg("-n").arg(tool).args(&args).status()
        } else if tool == "scoop" {
            // scoop is a script shim, not an executable; cmd resolves it.
            std::process::Command::new("cmd").arg("/C").arg(tool).args(&args).status()
        } else {
            std::process::Command::new(tool).args(&args).status()
        };
        if status.map(|s| s.success()).unwrap_or(false) && session::ffmpeg_path().is_some() {
            return (true, shown);
        }
    }
    (false, session::ffmpeg_install_hint())
}

fn which(bin: &str) -> Option<String> {
    // Windows has `where`, not `which`.
    let finder = if cfg!(target_os = "windows") { "where" } else { "which" };
    let out = std::process::Command::new(finder).arg(bin).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let path = String::from_utf8_lossy(&out.stdout).lines().next().unwrap_or("").trim().to_string();
    if path.is_empty() { None } else { Some(path) }
}

fn cli(cmd: &str, rest: &[String]) -> Result<i32> {
    let (flags, positional) = parse_args(rest);
    if cmd == "config" {
        if let Some(store) = flags.get("store") {
            if store.trim().is_empty() {
                return Err(error::AppError::new("bad_request", "--store needs a URL".to_string()));
            }
            config::save_store(store.trim())?;
        }
        if let Some(profile) = flags.get("profile") {
            if profile.trim().is_empty() {
                return Err(error::AppError::new("bad_request", "--profile needs a directory".to_string()));
            }
            config::save_profile(profile.trim())?;
        }
        print(&config::load()?.to_json());
        return Ok(0);
    }
    let mut ops = AdminOps::new(config::load()?)?;
    let flag = |k: &str| flags.get(k).map(String::as_str).filter(|s| !s.is_empty());
    let num = |k: &str| flags.get(k).and_then(|v| v.parse::<u64>().ok());
    let ref_v: Option<Value> = match flags.get("ref") {
        Some(v) if v.is_empty() => {
            return Err(error::AppError::new("bad_request", "--ref needs an element number".to_string()));
        }
        Some(v) => Some(json!(v.parse::<u64>().map_err(|_| {
            error::AppError::new("bad_request", format!("--ref must be a number from bc_page, got \"{v}\""))
        })?)),
        None => None,
    };
    let value = match cmd {
        "login" => ops.login(positional.first().map(String::as_str).unwrap_or("status"))?,
        "status" => ops.status()?,
        "open" => ops.open(flag("path"))?,
        "goto" => ops.goto(positional.first().map(String::as_str).or(flag("path")).unwrap_or("/manage/dashboard"))?,
        "page" => {
            let mode = flag("mode").unwrap_or("full");
            let page = ops.page(mode, num("max").unwrap_or(200) as u32, num("limit").unwrap_or(5000) as u32)?;
            print(&json!(ops::format_page(&page, mode)));
            return Ok(0);
        }
        "read" => {
            let r = ops.read(num("limit").unwrap_or(10000) as u32)?;
            print(&json!(r.get("text")));
            return Ok(0);
        }
        "click" => {
            // `click [ref]`: a bare number is a ref from the last page scan,
            // anything else is visible text to click.
            let mut ref_v = ref_v;
            let mut text = flag("text").map(str::to_string);
            if ref_v.is_none() && text.is_none() {
                if let Some(p) = positional.first() {
                    match p.parse::<u64>() {
                        Ok(n) => ref_v = Some(json!(n)),
                        Err(_) => text = Some(p.clone()),
                    }
                }
            }
            ops.click(ref_v.as_ref(), flag("selector"), text.as_deref())?
        }
        "type" => {
            let text_arg = positional
                .first()
                .map(String::as_str)
                .or(flags.get("value").map(String::as_str))
                .ok_or_else(|| error::AppError::new("bad_request", "type needs a value; pass \"\" to clear the field".to_string()))?;
            ops.type_into(
                ref_v.as_ref(),
                flag("selector"),
                flag("text"),
                text_arg,
                flags.contains_key("submit"),
            )?
        }
        "select" => {
            let choice = positional
                .first()
                .map(String::as_str)
                .ok_or_else(|| error::AppError::new("bad_request", "select needs an option value".to_string()))?;
            ops.select(ref_v.as_ref(), flag("selector"), flag("text"), choice)?
        }
        "check" => ops.check(
            ref_v.as_ref(),
            flag("selector"),
            flag("text"),
            flags.get("checked").map(|v| v.is_empty() || (v != "false" && v != "0")),
        )?,
        "next" => ops.next_page(positional.first().map(String::as_str).unwrap_or("next"))?,
        "upload" => ops.upload(
            ref_v.as_ref(),
            flag("selector"),
            flag("text"),
            positional.first().map(String::as_str).unwrap_or(""),
        )?,
        "key" => {
            let combo = positional
                .first()
                .map(String::as_str)
                .ok_or_else(|| error::AppError::new("bad_request", "key needs a combination such as Enter or Meta+a".to_string()))?;
            ops.key(combo)?
        }
        "scroll" => ops.scroll(
            positional.first().map(String::as_str).unwrap_or("down"),
            num("amount").map(|n| n as i64),
        )?,
        "query" => ops.query(
            positional.first().map(String::as_str).or(flag("selector")).unwrap_or("body"),
            num("limit").unwrap_or(50) as u32,
        )?,
        "find" => ops.find(&positional.join(" "))?,
        "shot" => ops.screenshot(positional.first().map(String::as_str).unwrap_or("shot"))?,
        "session" => ops.control(positional.first().map(String::as_str).unwrap_or("status"), None)?,
        "revert" => ops.revert(
            positional
                .first()
                .and_then(|s| s.parse::<u64>().ok())
                .ok_or_else(|| error::AppError::new("bad_request", "usage: bigcommerce-manager revert <action number>".to_string()))?,
        )?,
        "nav" => ops.nav(flag("query").or_else(|| positional.first().map(String::as_str)))?,
        "access" => ops.access(positional.first().map(String::as_str)),
        "crawl" => crawl(&mut ops, positional.first().map(String::as_str))?,
        "changelog" => {
            let out = flag("out").unwrap_or("docs");
            changelog::run(std::path::Path::new(out), flags.contains_key("update"))?
        }
        "inventory" => {
            let out = flag("out").unwrap_or("docs");
            inventory::build(&mut ops, std::path::Path::new(out), flags.contains_key("retry"), flag("only"), flag("as"))?
        }
        other => {
            return Err(error::AppError::new("unknown_command", format!("unknown command {other}. Try --help.")))
        }
    };
    print(&value);
    Ok(0)
}

fn print(v: &Value) {
    println!("{}", serde_json::to_string_pretty(v).unwrap_or_else(|_| v.to_string()));
}

/// Expand every side navigation menu and record the links, so `bc_nav` can
/// answer "where does this live" without the agent walking menus. Only the
/// shell frame is read: the content frame's own links are pages, not routes.
fn crawl(ops: &mut AdminOps, out: Option<&str>) -> Result<Value> {
    ops.goto("/manage/dashboard")?;
    let first = ops_snapshot(ops)?;
    let labels: Vec<String> = first
        .iter()
        .filter(|e| e.get("f").and_then(Value::as_u64) == Some(0))
        .filter(|e| e.get("role").and_then(Value::as_str) == Some("menuitem"))
        .filter_map(|e| e.get("name").and_then(Value::as_str))
        .map(|n| n.split("  ").next().unwrap_or(n).trim().to_string())
        .filter(|n| !n.is_empty() && n != "Home")
        // "Analytics NEW" is the badge, not the name.
        .map(|n| n.trim_end_matches(" NEW").trim().to_string())
        .collect();
    // B2B, Financing and Settings are plain links rather than menus with a
    // menuitem wrapper, so they are read from the same scan, not from labels.
    let mut leafs: Vec<(String, String)> = Vec::new();
    for e in &first {
        if e.get("f").and_then(Value::as_u64) != Some(0)
            || e.get("role").and_then(Value::as_str) != Some("link")
        {
            continue;
        }
        let name = e.get("name").and_then(Value::as_str).unwrap_or("").trim().to_string();
        let href = e.get("href").and_then(Value::as_str).unwrap_or("");
        if TOP_LEVEL.contains(&name.as_str()) && name != "Home" && href.contains("/manage") && !labels.contains(&name) {
            leafs.push((name, href.to_string()));
        }
    }

    let mut sections: Vec<Value> = Vec::new();
    for label in labels {
        // The nav is an accordion with several panels that can be open at once,
        // so close what is open before opening this one or the previous
        // section's links get recorded against this name.
        close_open_sections(ops)?;
        let opener = expand_button_for(ops, &label)?;
        let mut pages: Vec<Value> = Vec::new();
        if opener.is_none() {
            // A leaf: B2B, Financing and Settings are plain links.
            if let Some(page) = leaf_page(ops, &label)? {
                pages.push(page);
            }
        } else if let Some((f, path)) = opener {
            // locate scrolls the button into view first: the nav runs past the
            // fold once a section is open, and a click off-screen goes nowhere.
            if let Ok(hit) = ops.locate(f, path) {
                let x = hit.get("x").and_then(Value::as_i64).unwrap_or(-1);
                let y = hit.get("y").and_then(Value::as_i64).unwrap_or(-1);
                ops.click_point(x, y)?;
                browser::sleep(400);
            }
            for e in ops_snapshot(ops)? {
                if e.get("f").and_then(Value::as_u64) != Some(0) {
                    continue;
                }
                if e.get("role").and_then(Value::as_str) != Some("link") {
                    continue;
                }
                let Some(href) = e.get("href").and_then(Value::as_str) else { continue };
                let name = e.get("name").and_then(Value::as_str).unwrap_or("").trim().to_string();
                if let Some(page) = page_from(&name, href)
                    && !pages.iter().any(|p| p.get("path") == page.get("path")) {
                        pages.push(page);
                    }
            }
        }
        if !pages.is_empty() {
            sections.push(json!({ "name": label, "pages": pages }));
        }
    }
    for (name, href) in leafs {
        if let Some(page) = page_from_with(&name, &href, true) {
            sections.push(json!({ "name": name, "pages": [page] }));
        }
    }
    // Leaf sections (Settings, B2B) hold their real pages inside the section
    // page itself, not in the side menu. Read one level down for those.
    deepen_leaf_sections(ops, &mut sections)?;

    if sections.is_empty() {
        return Err(error::AppError::new(
            "crawl_empty",
            "crawl found no sections; the profile may not be signed in. The navigation map was left unchanged.".to_string(),
        ));
    }

    let map = json!({
        "generatedAt": session::iso_now(),
        "store": ops.store(),
        "sections": sections,
    });
    let target = out.unwrap_or("knowledge/navmap.json");
    std::fs::write(target, serde_json::to_string_pretty(&map).unwrap_or_default() + "\n")?;
    let links: usize = sections
        .iter()
        .map(|s| s.get("pages").and_then(Value::as_array).map(Vec::len).unwrap_or(0))
        .sum();
    Ok(json!({
        "wrote": target,
        "sections": sections.len(),
        "links": links,
        "note": "rebuild the binary to embed the new map",
    }))
}

fn close_open_sections(ops: &mut AdminOps) -> Result<()> {
    for _ in 0..12 {
        let scan = ops_snapshot(ops)?;
        let open = scan.iter().find(|e| {
            e.get("f").and_then(Value::as_u64) == Some(0)
                && e.get("role").and_then(Value::as_str) == Some("button")
                && e.get("name").and_then(Value::as_str) == Some("Collapse")
        });
        let Some(btn) = open else { return Ok(()) };
        let f = btn.get("f").and_then(Value::as_u64).unwrap_or(0);
        let path = btn.get("p").cloned().unwrap_or(Value::Null);
        if let Ok(hit) = ops.locate(f, path) {
            let x = hit.get("x").and_then(Value::as_i64).unwrap_or(-1);
            let y = hit.get("y").and_then(Value::as_i64).unwrap_or(-1);
            ops.click_point(x, y)?;
            browser::sleep(250);
        }
    }
    Ok(())
}

/// For a section the side navigation only links to, read the page it lands on
/// and record what it links to. One level, capped, no recursion.
fn deepen_leaf_sections(ops: &mut AdminOps, sections: &mut [Value]) -> Result<()> {
    for section in sections.iter_mut() {
        let pages = section.get("pages").and_then(Value::as_array).cloned().unwrap_or_default();
        if pages.len() > 1 {
            continue;
        }
        let Some(path) = pages.first().and_then(|p| p.get("path")).and_then(Value::as_str) else { continue };
        let path = path.to_string();
        if ops.goto(&path).is_err() {
            continue;
        }
        let mut found: Vec<Value> = pages.clone();
        for e in ops_snapshot(ops)? {
            if e.get("f").and_then(Value::as_u64) == Some(0) {
                continue;
            }
            if e.get("role").and_then(Value::as_str) != Some("link") {
                continue;
            }
            let Some(href) = e.get("href").and_then(Value::as_str) else { continue };
            let Some(page) = page_from(e.get("name").and_then(Value::as_str).unwrap_or(""), href) else { continue };
            // Settings pages live under /manage/microapps/, not under the
            // section path the menu links to.
            let found_path = page.get("path").and_then(Value::as_str).unwrap_or("");
            if !found_path.starts_with(path.as_str()) && !found_path.starts_with("/manage/microapps/") {
                continue;
            }
            if found.iter().any(|p| p.get("path") == page.get("path")) {
                continue;
            }
            found.push(page);
            if found.len() >= 40 {
                break;
            }
        }
        if let Some(obj) = section.as_object_mut() {
            obj.insert("pages".into(), Value::Array(found));
        }
    }
    let _ = ops.goto("/manage/dashboard");
    Ok(())
}

/// The Expand button that belongs to one top-level menu item, by position in
/// the shell frame's DOM order.
fn expand_button_for(ops: &mut AdminOps, label: &str) -> Result<Option<(u64, Value)>> {
    let scan = ops_snapshot(ops)?;
    let nav: Vec<&Value> = scan
        .iter()
        .filter(|e| e.get("f").and_then(Value::as_u64) == Some(0))
        .collect();
    let mut seen_label = false;
    for e in nav {
        let role = e.get("role").and_then(Value::as_str).unwrap_or("");
        let name = e.get("name").and_then(Value::as_str).unwrap_or("");
        if role == "menuitem" {
            seen_label = name.starts_with(label);
            continue;
        }
        if seen_label && role == "button" && (name == "Expand" || name == "Collapse") {
            let f = e.get("f").and_then(Value::as_u64).unwrap_or(0);
            let path = e.get("p").cloned().unwrap_or(Value::Null);
            return Ok(Some((f, path)));
        }
    }
    Ok(None)
}

/// The link a leaf menu item points at (B2B, Financing, Settings).
fn leaf_page(ops: &mut AdminOps, label: &str) -> Result<Option<Value>> {
    for e in ops_snapshot(ops)? {
        if e.get("f").and_then(Value::as_u64) != Some(0) {
            continue;
        }
        if e.get("role").and_then(Value::as_str) != Some("link") {
            continue;
        }
        let name = e.get("name").and_then(Value::as_str).unwrap_or("").trim();
        if name != label {
            continue;
        }
        if let Some(href) = e.get("href").and_then(Value::as_str)
            && let Some(page) = page_from(name, href) {
                return Ok(Some(page));
            }
    }
    Ok(None)
}

/// Top-level entries, which show up inside every expanded panel and belong to
/// the menu itself rather than to the section being read.
const TOP_LEVEL: [&str; 12] = [
    "Home", "Orders", "Products", "Customers", "Storefront", "Marketing", "Analytics", "Apps", "B2B",
    "Channels", "Financing", "Settings",
];

fn page_from(name: &str, href: &str) -> Option<Value> {
    page_from_with(name, href, false)
}

/// A leaf section's own menu link is its page, even though the label matches a
/// top-level menu name.
fn page_from_with(name: &str, href: &str, allow_top_level: bool) -> Option<Value> {
    if !href.contains("/manage") || name.is_empty() || (!allow_top_level && TOP_LEVEL.contains(&name)) {
        return None;
    }
    let path = href
        .split("://")
        .nth(1)
        .and_then(|r| r.find('/').map(|i| &r[i..]))
        .unwrap_or(href)
        .to_string();
    if path.contains('#') || path.contains("legacy") || path == "/manage/dashboard" {
        return None;
    }
    // Card links read "Store profile Basic information about your store"; keep
    // enough of it to recognise, not the whole paragraph.
    let label: String = name.chars().take(60).collect();
    Some(json!({ "name": label.trim_end(), "path": paths::clean(&path) }))
}

fn ops_snapshot(ops: &mut AdminOps) -> Result<Vec<Value>> {
    let page = ops.page("elements", 600, 0)?;
    Ok(page.get("elements").and_then(Value::as_array).cloned().unwrap_or_default())
}

fn parse_args(rest: &[String]) -> (BTreeMap<String, String>, Vec<String>) {
    const SWITCHES: [&str; 3] = ["submit", "retry", "update"];
    let mut flags = BTreeMap::new();
    let mut positional = Vec::new();
    let mut i = 0;
    while i < rest.len() {
        let a = &rest[i];
        if let Some(key) = a.strip_prefix("--") {
            if SWITCHES.contains(&key) {
                flags.insert(key.to_string(), "1".to_string());
                i += 1;
                continue;
            }
            let next = rest.get(i + 1);
            match next {
                Some(v) if !v.starts_with("--") => {
                    flags.insert(key.to_string(), v.clone());
                    i += 2;
                }
                _ => {
                    // A flag with no value is recorded as empty so callers can
                    // reject it (--ref, --store, --profile) instead of acting
                    // on a made-up "1".
                    flags.insert(key.to_string(), String::new());
                    i += 1;
                }
            }
        } else {
            positional.push(a.clone());
            i += 1;
        }
    }
    (flags, positional)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn switches_do_not_consume_the_next_positional_argument() {
        let (flags, positional) = parse_args(&args(&["--submit", "hello"]));
        assert_eq!(flags.get("submit").map(String::as_str), Some("1"));
        assert_eq!(positional, vec!["hello".to_string()]);
    }

    #[test]
    fn a_value_flag_without_a_value_is_empty_not_one() {
        let (flags, positional) = parse_args(&args(&["--ref"]));
        assert_eq!(flags.get("ref").map(String::as_str), Some(""));
        assert!(positional.is_empty());
        let (flags, _) = parse_args(&args(&["--checked"]));
        assert_eq!(flags.get("checked").map(String::as_str), Some(""));
    }

    #[test]
    fn ordinary_flags_still_take_their_value() {
        let (flags, positional) = parse_args(&args(&["--ref", "12", "Save", "--text", "Save now"]));
        assert_eq!(flags.get("ref").map(String::as_str), Some("12"));
        assert_eq!(flags.get("text").map(String::as_str), Some("Save now"));
        assert_eq!(positional, vec!["Save".to_string()]);
    }
}
