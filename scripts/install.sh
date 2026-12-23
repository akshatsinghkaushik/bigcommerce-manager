#!/bin/sh
# One command setup for macOS and Linux:
#   ./scripts/install.sh
#
# Installs Rust if it is missing, builds the server, puts the binary on PATH,
# then checks Chrome and installs ffmpeg if a package manager can.
set -eu

REPO="https://github.com/akshatsinghkaushik/bigcommerce-manager"
DIR="${BC_DIR:-$HOME/.local/share/bigcommerce-manager/src}"
BIN_DIR="${BIN_DIR:-$HOME/.local/bin}"

say() { printf '\n== %s\n' "$*"; }

say "1/4 Rust toolchain"
if ! command -v cargo >/dev/null 2>&1; then
  echo "installing Rust (rustup, minimal profile)"
  curl -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --no-modify-path
  # shellcheck disable=SC1091
  . "$HOME/.cargo/env"
fi
cargo --version

say "2/4 source"
if [ -d "$DIR/.git" ]; then
  git -C "$DIR" pull -q --ff-only
  echo "updated $DIR"
else
  mkdir -p "$(dirname "$DIR")"
  git clone -q "$REPO" "$DIR"
  echo "cloned to $DIR"
fi

say "3/4 build"
cargo build --release --manifest-path "$DIR/Cargo.toml" --target-dir "$DIR/target"
mkdir -p "$BIN_DIR"
cp "$DIR/target/release/bigcommerce-manager" "$BIN_DIR/bigcommerce-manager"
echo "installed $BIN_DIR/bigcommerce-manager"

say "4/4 checks"
"$BIN_DIR/bigcommerce-manager" setup || true

case ":$PATH:" in
  *":$BIN_DIR:"*) ;;
  *) printf '\nAdd this to your shell profile:\n  export PATH="%s:$PATH"\n' "$BIN_DIR" ;;
esac

cat <<'EOF'

Two steps left:

  bigcommerce-manager config --store https://store-abc.mybigcommerce.com
  bigcommerce-manager login open      # sign in once in the window that opens

EOF
