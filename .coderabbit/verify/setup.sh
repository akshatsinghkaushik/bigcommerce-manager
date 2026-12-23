#!/usr/bin/env bash
# Prepares the CodeRabbit Verify sandbox for bigcommerce-manager.
#
# Installs the Linux packages Rust and Tauri need, a Chrome for the window UI
# tests, and warms the Rust and Node builds from the snapshot. It never changes
# tracked files; target/, node_modules/ and app/dist/ are gitignored.
set -euo pipefail
export DEBIAN_FRONTEND=noninteractive
export PATH="$HOME/.cargo/bin:$PATH"

SUDO=""
if [ "$(id -u)" -ne 0 ] && command -v sudo >/dev/null 2>&1; then
  SUDO="sudo"
fi

if command -v apt-get >/dev/null 2>&1; then
  $SUDO apt-get update -y
  $SUDO apt-get install -y --no-install-recommends \
    build-essential ca-certificates curl wget git pkg-config libssl-dev \
    libgtk-3-dev libwebkit2gtk-4.1-dev libjavascriptcoregtk-4.1-dev \
    libsoup-3.0-dev libayatana-appindicator3-dev librsvg2-dev patchelf xvfb ffmpeg unzip
fi

# The locked Tauri dependencies need Rust 1.92 (the README floor of 1.88 is not
# enough for app/src-tauri).
if ! command -v cargo >/dev/null 2>&1 || ! cargo --version | awk '{exit !($2 + 0 >= 1.92)}'; then
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain 1.92.0
fi
rustc --version
cargo --version

# Node 22 or newer for Vite, Playwright and the node:test suites.
if ! command -v node >/dev/null 2>&1 || [ "$(node -p 'process.versions.node.split(".")[0]')" -lt 22 ]; then
  curl -fsSL https://deb.nodesource.com/setup_22.x | $SUDO bash -
  $SUDO apt-get install -y nodejs
fi
node --version

# Google Chrome, because app/tests/ui.test.mjs launches channel "chrome".
if ! command -v google-chrome >/dev/null 2>&1; then
  curl -fsSL https://dl.google.com/linux/direct/google-chrome-stable_current_amd64.deb -o /tmp/google-chrome.deb
  $SUDO apt-get install -y /tmp/google-chrome.deb || $SUDO dpkg -i /tmp/google-chrome.deb || true
  rm -f /tmp/google-chrome.deb
fi
google-chrome --version || true

# Warm the builds: release manager and the debug test binaries.
cargo build --release
cargo test --no-run
(cd app && npm ci --no-audit --no-fund)
(cd app/src-tauri && cargo test --no-run)
