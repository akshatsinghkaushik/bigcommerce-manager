//! Checking for a newer release of the app and putting it in place.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use super::deps::platform;
use super::llama;
use super::ops::OpHandle;

pub const RELEASES: &str = "https://api.github.com/repos/akshatsinghkaushik/bigcommerce-manager/releases/latest";
const PREVIOUS: &str = ".previous";

/// The one asset of a release that installs on a platform.
pub fn pick_asset(platform: &str, assets: &[Value]) -> Option<Value> {
    let name = |a: &Value| a.get("name").and_then(Value::as_str).unwrap_or("").to_string();
    let want: Vec<Box<dyn Fn(&str) -> bool>> = match platform {
        "macos-arm64" => vec![Box::new(|n: &str| n.ends_with("universal-macos.app.zip")), Box::new(|n| n.ends_with("arm64-macos.app.zip"))],
        "macos-x64" => vec![Box::new(|n: &str| n.ends_with("universal-macos.app.zip")), Box::new(|n| n.ends_with("x64-macos.app.zip"))],
        "windows" => vec![Box::new(|n: &str| n.ends_with("-setup.exe")), Box::new(|n| n.ends_with(".msi"))],
        _ => vec![Box::new(|n: &str| n.ends_with(".AppImage")), Box::new(|n: &str| n.ends_with(".deb"))],
    };
    want.iter().find_map(|w| assets.iter().find(|a| w(&name(a)))).cloned()

}

/// `latest` is newer than `current` when compared number by number.
pub fn newer(latest: &str, current: &str) -> bool {
    let numbers = |v: &str| -> Vec<u64> {
        v.trim_start_matches('v').split('.').map(|p| p.trim_start_matches(|c: char| !c.is_ascii_digit()).parse().unwrap_or(0)).collect()
    };
    let (l, c) = (numbers(latest), numbers(current));
    for i in 0..l.len().max(c.len()) {
        let (a, b) = (l.get(i).copied().unwrap_or(0), c.get(i).copied().unwrap_or(0));
        if a != b {
            return a > b;
        }
    }
    false
}

pub async fn check(current: &str) -> Value {
    let base = std::env::var("BCM_RELEASES_URL").unwrap_or_else(|_| RELEASES.to_string());
    let reply = match reqwest::Client::builder().timeout(std::time::Duration::from_secs(15)).build() {
        Ok(client) => client.get(base).header("user-agent", "bigcommerce-manager").send().await,
        Err(e) => Err(e),
    };
    let body: Value = match reply {
        Ok(r) if r.status().is_success() => r.json().await.unwrap_or(Value::Null),
        Ok(r) => {
            let note = if r.status().as_u16() == 404 { "no release has been published" } else { "the release lookup failed" };
            return json!({ "app": { "current": current, "latest": null, "available": false, "note": format!("{note} ({})", r.status().as_u16()) } });
        }
        Err(e) => return json!({ "app": { "current": current, "latest": null, "available": false, "note": format!("could not reach the releases: {e}") } }),
    };
    let latest = body.get("tag_name").and_then(Value::as_str).unwrap_or("").trim_start_matches('v').to_string();
    let asset = pick_asset(platform(), body.get("assets").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]));
    let asset_json = asset
        .as_ref()
        .map(|a| {
            json!({
                "name": a.get("name"),
                "url": a.get("browser_download_url"),
                "bytes": a.get("size"),
                "inPlace": platform().starts_with("macos"),
            })
        })
        .unwrap_or(Value::Null);
    let available = !latest.is_empty() && newer(&latest, current);
    let note = if available && asset.is_none() { Some("this release has no download for this platform".to_string()) } else { None };
    json!({
        "app": {
            "current": current,
            "latest": if latest.is_empty() { None } else { Some(latest.clone()) },
            "available": available,
            "url": body.get("html_url"),
            "publishedAt": body.get("published_at"),
            "asset": asset_json,
            "note": note,
        }
    })
}

/// The `.app` bundle the running executable is inside, if it is inside one.
pub fn installed_bundle(exe: &Path) -> Option<PathBuf> {
    exe.ancestors().find(|p| p.extension().is_some_and(|e| e == "app")).map(Path::to_path_buf)
}

pub fn find_app(dir: &Path) -> Option<PathBuf> {
    std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).find(|p| p.extension().is_some_and(|e| e == "app"))
}

pub fn previous_bundle(installed: &Path) -> PathBuf {
    let name = installed.file_name().and_then(|n| n.to_str()).unwrap_or("app");
    installed.with_file_name(format!("{name}{PREVIOUS}"))
}

/// Put the app inside `archive` where `installed` is, and return the path that
/// was installed. The old bundle is kept beside it until the new one has
/// started, so a failed start does not cost the user their working app.
pub fn install_macos(archive: &Path, installed: &Path) -> Result<PathBuf, String> {
    let folder = installed.parent().ok_or("the app has no folder")?.to_path_buf();
    if !is_writable(&folder) {
        return Err(format!("the app cannot write to {}. Move the app to Applications and try again.", folder.display()));
    }
    // Stage on the same filesystem as the installed app, so the final rename
    // into place cannot fail across mount points.
    let staging = folder.join(format!(".bcm-update-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&staging).map_err(|e| e.to_string())?;
    let status = std::process::Command::new("unzip").arg("-qo").arg(archive).arg("-d").arg(&staging).status();
    match status {
        Ok(s) if s.success() => {}
        Ok(s) => {
            let _ = std::fs::remove_dir_all(&staging);
            return Err(format!("the download could not be unpacked (unzip exited {s})"));
        }
        Err(e) => {
            let _ = std::fs::remove_dir_all(&staging);
            return Err(e.to_string());
        }
    }
    let unpacked = match find_app(&staging) {
        Some(app) => app,
        None => {
            let _ = std::fs::remove_dir_all(&staging);
            return Err("the download holds no app bundle".to_string());
        }
    };
    let previous = previous_bundle(installed);
    let _ = std::fs::remove_dir_all(&previous);
    std::fs::rename(installed, &previous).map_err(|e| format!("the running app could not be moved aside: {e}"))?;
    if let Err(e) = std::fs::rename(&unpacked, installed) {
        let _ = std::fs::rename(&previous, installed);
        let _ = std::fs::remove_dir_all(&staging);
        return Err(format!("the new app could not be moved into place: {e}"));
    }
    let _ = std::fs::remove_dir_all(&staging);
    Ok(installed.to_path_buf())
}

/// Start the app at `bundle` once this process has exited, through a shell
/// that outlives it.
pub fn launch_after_exit(bundle: &Path) -> Result<(), String> {
    let quoted = bundle.display().to_string().replace('\'', "'\\''");
    std::process::Command::new("/bin/sh")
        .arg("-c")
        .arg(format!("sleep 2; exec open '{}'", quoted))
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("the new app could not be started: {e}"))
}

pub fn remove_previous(installed: &Path) {
    let _ = std::fs::remove_dir_all(previous_bundle(installed));
}

fn is_writable(dir: &Path) -> bool {
    std::process::Command::new("/bin/test").arg("-w").arg(dir).status().map(|s| s.success()).unwrap_or(false)
}

pub async fn install(asset_url: &str, asset_name: &str, op: &OpHandle) -> Result<String, String> {
    let folder = std::env::temp_dir().join(format!("bcm-update-{}", std::process::id()));
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    let archive = folder.join(asset_name);
    op.line("info", &format!("downloading {asset_name}"));
    llama::download(asset_url, &archive, |seen, total| op.progress(seen, total)).await?;
    op.line("info", "download finished, unpacking");
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let installed = installed_bundle(&exe).ok_or("the app is not running from an app bundle, so it cannot replace itself")?;
    install_macos(&archive, &installed)?;
    op.line("info", &format!("installed {}", installed.display()));
    launch_after_exit(&installed)?;
    Ok(installed.display().to_string())
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use serde_json::{json, Value};

    use super::{find_app, installed_bundle, newer, pick_asset, previous_bundle};

    fn assets(names: &[&str]) -> Vec<Value> {
        names.iter().map(|n| json!({ "name": n, "browser_download_url": format!("https://example.test/{n}") })).collect()
    }

    #[test]
    fn a_higher_version_is_newer() {
        assert!(newer("0.1.5", "0.1.4"));
        assert!(newer("0.2.0", "0.1.9"));
        assert!(newer("v1.0.0", "0.9.9"));
    }

    #[test]
    fn the_same_or_a_lower_version_is_not_newer() {
        assert!(!newer("0.1.4", "0.1.4"));
        assert!(!newer("0.1.3", "0.1.4"));
        assert!(!newer("", "0.1.4"));
        assert!(!newer("not-a-version", "0.1.4"));
    }

    #[test]
    fn macos_prefers_the_universal_app_zip_over_an_arm_one() {
        let all = assets(&["BigCommerce.Manager_0.1.5_x64-setup.exe", "X-0.1.5-arm64-macos.app.zip", "X-0.1.5-universal-macos.app.zip", "X-0.1.5_universal.dmg"]);
        let picked = pick_asset("macos-x64", &all).expect("a mac asset");
        assert_eq!(picked["name"], "X-0.1.5-universal-macos.app.zip");
        let arm_only = assets(&["X-0.1.5-arm64-macos.app.zip"]);
        assert_eq!(pick_asset("macos-arm64", &arm_only).unwrap()["name"], "X-0.1.5-arm64-macos.app.zip");
    }

    #[test]
    fn windows_linux_and_an_unknown_release_pick_their_installer_or_nothing() {
        let windows = assets(&["X_0.1.5_x64_en-US.msi", "X_0.1.5_x64-setup.exe"]);
        assert_eq!(pick_asset("windows", &windows).unwrap()["name"], "X_0.1.5_x64-setup.exe");
        let linux = assets(&["X_0.1.5_amd64.deb", "X_0.1.5_amd64.AppImage"]);
        assert_eq!(pick_asset("linux", &linux).unwrap()["name"], "X_0.1.5_amd64.AppImage");
        assert!(pick_asset("macos-arm64", &windows).is_none());
        assert!(pick_asset("linux", &[]).is_none());
    }

    #[test]
    fn the_bundle_is_the_nearest_app_folder() {
        let exe = Path::new("/Applications/BigCommerce Manager.app/Contents/MacOS/bigcommerce-manager-app");
        assert_eq!(installed_bundle(exe), Some(Path::new("/Applications/BigCommerce Manager.app").to_path_buf()));
        assert_eq!(installed_bundle(Path::new("/usr/bin/app")), None);
    }

    #[test]
    fn the_previous_bundle_sits_beside_the_app() {
        let installed = Path::new("/Applications/BigCommerce Manager.app");
        assert_eq!(previous_bundle(installed), Path::new("/Applications/BigCommerce Manager.app.previous").to_path_buf());
    }

    #[test]
    fn unpacking_holds_the_app() {
        let dir = std::env::temp_dir().join(format!("bcm-update-find-app-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("BigCommerce Manager.app")).unwrap();
        assert_eq!(find_app(&dir), Some(dir.join("BigCommerce Manager.app")));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
