#!/bin/sh
# inkrun installer.
#
#   curl -fsSL https://raw.githubusercontent.com/thisisforlearn/inkrun/main/install.sh | sh
#
# Choose prebuilt binary or source build with INKRUN_INSTALL=prebuilt|source,
# or answer the prompt when the script has a terminal.
set -eu

REPO="thisisforlearn/inkrun"
RAW="https://raw.githubusercontent.com/$REPO/main"
RELEASES="https://github.com/$REPO/releases/latest/download"
MODE="${INKRUN_INSTALL:-}"

say() { printf '%s\n' "inkrun: $*"; }
die() { printf '%s\n' "inkrun: $*" >&2; exit 1; }

case "${1:-}" in
  -h|--help)
    printf '%s\n' "inkrun installer" "" "Usage: install.sh [--prebuilt|--source]" "" \
      "  --prebuilt  download the release binary for this machine (no Rust needed)" \
      "  --source    build from source with -C target-cpu=native" "" \
      "Environment: INKRUN_INSTALL=prebuilt|source, INKRUN_PREFIX=<install dir>"
    exit 0
    ;;
  --prebuilt) MODE=prebuilt ;;
  --source) MODE=source ;;
esac

# ---- where are we -----------------------------------------------------------
TERMUX=0
case "${PREFIX:-}" in
  *com.termux*) TERMUX=1 ;;
esac
if [ -d /data/data/com.termux/files/usr ] && [ -z "${PREFIX:-}" ]; then
  PREFIX=/data/data/com.termux/files/usr
  TERMUX=1
fi

OS="$(uname -s)"
ARCH="$(uname -m)"
case "$ARCH" in
  aarch64|arm64) ARCH=aarch64 ;;
  armv7*|armv8l|arm) ARCH=arm ;;
  x86_64|amd64) ARCH=x86_64 ;;
  i386|i686) ARCH=x86 ;;
  *) die "unsupported processor: $ARCH" ;;
esac

BIN=inkrun
if [ "$OS" = "Windows_NT" ] || [ "${OS#MINGW}" != "$OS" ] || [ "${OS#MSYS}" != "$OS" ]; then
  die "on Windows use: cargo install --path .  (or download inkrun-x86_64-pc-windows-msvc.zip from the releases)"
fi

# ---- pick a target ---------------------------------------------------------
if [ "$TERMUX" = 1 ]; then
  case "$ARCH" in
    aarch64) TARGET=aarch64-linux-android ;;
    arm) TARGET=armv7-linux-androideabi ;;
    x86_64) TARGET=x86_64-linux-android ;;
    *) TARGET="" ;;
  esac
elif [ "$OS" = "Linux" ]; then
  case "$ARCH" in
    x86_64) TARGET=x86_64-unknown-linux-musl ;;
    aarch64) TARGET=aarch64-unknown-linux-musl ;;
    *) TARGET="" ;;
  esac
else
  TARGET=""
fi

# ---- choose a mode ---------------------------------------------------------
if [ -z "$MODE" ]; then
  if [ -t 0 ] && [ -t 1 ]; then
    printf '%s\n' "How would you like to install inkrun?"
    [ -n "$TARGET" ] && printf '%s\n' "  1) prebuilt binary for $TARGET (fast, no Rust)"
    printf '%s\n' "  2) build from source with target-cpu=native (needs Rust)"
    printf '%s' "Choose [1]: "
    read -r answer || answer=""
    case "$answer" in
      2) MODE=source ;;
      *) MODE=prebuilt ;;
    esac
  else
    MODE=prebuilt
  fi
fi

# ---- install location ------------------------------------------------------
if [ -n "${INKRUN_PREFIX:-}" ]; then
  DEST="$INKRUN_PREFIX"
elif [ "$TERMUX" = 1 ]; then
  DEST="$PREFIX/bin"
elif [ -w /usr/local/bin ] 2>/dev/null; then
  DEST=/usr/local/bin
else
  DEST="$HOME/.local/bin"
fi
mkdir -p "$DEST"

TMP="$(mktemp -d 2>/dev/null || mktemp -d -t inkrun)"
trap 'rm -rf "$TMP"' EXIT INT TERM

have() { command -v "$1" >/dev/null 2>&1; }

# ---- prebuilt --------------------------------------------------------------
install_prebuilt() {
  [ -n "$TARGET" ] || return 1
  ASSET="inkrun-$TARGET.tar.gz"
  say "downloading $ASSET"
  if ! curl -fL --progress-bar "$RELEASES/$ASSET" -o "$TMP/$ASSET"; then
    say "no prebuilt binary for $TARGET yet"
    return 1
  fi
  if curl -fsL "$RELEASES/$ASSET.sha256" -o "$TMP/$ASSET.sha256" 2>/dev/null; then
    expected="$(cut -d' ' -f1 "$TMP/$ASSET.sha256")"
    if have sha256sum; then actual="$(sha256sum "$TMP/$ASSET" | cut -d' ' -f1)"
    elif have shasum; then actual="$(shasum -a 256 "$TMP/$ASSET" | cut -d' ' -f1)"
    else actual="$expected"; fi
    [ "$expected" = "$actual" ] || die "checksum mismatch, refusing to install"
    say "checksum ok"
  fi
  tar -xzf "$TMP/$ASSET" -C "$TMP"
  [ -f "$TMP/$BIN" ] || die "the archive did not contain $BIN"
  install -m 0755 "$TMP/$BIN" "$DEST/$BIN"
}

# ---- source ----------------------------------------------------------------
install_source() {
  if have cargo; then
    :
  elif [ "$TERMUX" = 1 ]; then
    say "Rust is not installed; installing it with pkg (this is the only dev tool fetched)"
    pkg install -y rust
  else
    die "Rust is not installed. Install it from https://rustup.rs and run this again."
  fi
  SRC="$TMP/src"
  if [ -f Cargo.toml ] && [ -d src ]; then
    say "building the checkout in $PWD"
    SRC="$PWD"
  else
    say "fetching the source"
    curl -fL --progress-bar "$RAW/Cargo.toml" -o "$TMP/Cargo.toml" || die "could not fetch the source"
    mkdir -p "$SRC"
    for f in Cargo.lock build.rs; do
      curl -fsL "$RAW/$f" -o "$SRC/$f" 2>/dev/null || true
    done
    curl -fsL "$RAW/README.md" -o "$SRC/README.md" 2>/dev/null || true
    curl -fsL "$RAW/LICENSE" -o "$SRC/LICENSE" 2>/dev/null || true
    mkdir -p "$SRC/src" "$SRC/static/fonts"
    curl -fsL "$RAW/src/main.rs" -o "$SRC/src/main.rs" || die "could not fetch the source"
    for f in app.rs auth.rs db.rs http.rs md.rs util.rs views.rs; do
      curl -fsL "$RAW/src/$f" -o "$SRC/src/$f" || die "could not fetch src/$f"
    done
    for f in style.css app.js favicon.svg; do
      curl -fsL "$RAW/static/$f" -o "$SRC/static/$f" || die "could not fetch static/$f"
    done
    for f in zilla-slab-700.woff2 spectral-400.woff2 spectral-500.woff2 spectral-400-italic.woff2 OFL.txt; do
      curl -fsL "$RAW/static/fonts/$f" -o "$SRC/static/fonts/$f" || die "could not fetch static/fonts/$f"
    done
  fi
  say "building (this takes a few minutes on a phone; the progress bar is cargo's own)"
  ( cd "$SRC" && RUSTFLAGS="-C target-cpu=native" cargo build --release --locked )
  install -m 0755 "$SRC/target/release/$BIN" "$DEST/$BIN"
}

DONE=0
if [ "$MODE" = prebuilt ]; then
  if install_prebuilt; then DONE=1; else say "falling back to a source build"; fi
fi
if [ "$DONE" = 0 ]; then
  install_source
fi

say "installed $DEST/$BIN"
say "start it with: $BIN"
say "then open http://127.0.0.1:8080 and read the desk password in the terminal"
say "data lives in ./data unless INKRUN_DATA_DIR says otherwise"
