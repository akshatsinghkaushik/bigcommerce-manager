# Maintaining

## Keep the generated data fresh

```mermaid
flowchart LR
    a[changelog] -->|navigation changed| b[crawl] --> c[inventory] --> d[read the diff] --> e[update recipes and tests]
```

| Data | Command | Notes |
| --- | --- | --- |
| Route map, `knowledge/navmap.json` | `bigcommerce-manager crawl`, then `cargo build --release` | the map is built into the binary |
| Feature inventory, `docs/features/` | `bigcommerce-manager inventory` | about 12 minutes. `--retry` redoes only unsupported pages, `--only <path>` one |
| Changelog snapshot | `bigcommerce-manager changelog`, `--update` to accept | a weekly job logs new entries to `~/Library/Logs/bigcommerce-changelog.log` |

A page that flips from `[Supported]` to `[WIP]` is a driver bug or a platform
change.

## Release

Pushing to `main` does not create a release. `.github/workflows/release.yml`
runs only when a `v*` tag is pushed (or manually dispatched), so cut a release
with the steps below.

| Step | Do |
| --- | --- |
| 1 | bump `Cargo.toml`, `app/src-tauri/Cargo.toml`, `app/src-tauri/tauri.conf.json`, `app/package.json` (and the lock file) |
| 2 | move `[Unreleased]` in `CHANGELOG.md` under the version |
| 3 | tag `v<version>` and push it. CI builds Windows and Linux |
| 4 | build macOS here (`app/scripts/build-macos.sh`) and attach the zip and dmg |
| 5 | `gh workflow run windows-smoke -f tag=v<version>` |

The in-app macOS update installs the zip, so every release needs it.

## Signing (wired, off)

| Platform | Turns on when |
| --- | --- |
| macOS | a `Developer ID Application` identity is in the keychain. Notarises with `APPLE_ID`, `APPLE_PASSWORD`, `APPLE_TEAM_ID` |
| Windows | the `WINDOWS_CERT_PFX` and `WINDOWS_CERT_PASSWORD` secrets exist |
