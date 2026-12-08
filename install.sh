#!/bin/sh
# inkrun installer.
#
#   curl -fsSL https://raw.githubusercontent.com/thisisforlearn/inkrun/main/install.sh | sh
#
# Choose a prebuilt binary or a source build with INKRUN_INSTALL=prebuilt|source,
# or answer the prompt when the script has a terminal.
set -eu

REPO="thisisforlearn/inkrun"
BRANCH="main"
RAW="https://raw.githubusercontent.com/$REPO/$BRANCH"
RELEASES="https://github.com/$REPO/releases/latest/download"
TARBALL="https://codeload.github.com/$REPO/tar.gz/refs/heads/$BRANCH"
MODE="${INKRUN_INSTALL:-}"

say() { printf '%s\n' "inkrun: $*"; }
warn() { printf '%s\n' "inkrun: $*" >&2; }
die() { printf '%s\n' "inkrun: $*" >&2; exit 1; }
have() { command -v "$1" >/dev/null 2>&1; }

case "${1:-}" in
  -h|--help)
    printf '%s\n' "inkrun installer" "" "Usage: install.sh [--prebuilt|--source]" "" \
      "  --prebuilt  download the release binary for this machine (no Rust needed)" \
      "  --source    build from source with -C target-cpu=native" "" \
      "Environment:" \
      "  INKRUN_INSTALL=prebuilt|source   the same choice without arguments" \
      "  INKRUN_BINDIR=<dir>             where the inkrun binary goes"
    exit 0
    ;;
  --prebuilt) MODE=prebuilt ;;
  --source) MODE=source ;;
  "") ;;
  *) die "unknown option: $1 (try --help)" ;;
esac

case "$MODE" in
  ""|prebuilt|source) ;;
  *) die "INKRUN_INSTALL must be prebuilt or source, not '$MODE'" ;;
esac

# ---- where are we ---------------------------------------------------------
TERMUX=0
case "${PREFIX:-}" in
  *com.termux*) TERMUX=1 ;;
esac
if [ "$TERMUX" = 0 ] && [ -d /data/data/com.termux/files/usr ]; then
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
esac

case "$OS" in
  MINGW*|MSYS*|CYGWIN*)
    die "on Windows: cargo install --path ., or download inkrun-x86_64-pc-windows-msvc.tar.gz from the releases and unpack it with tar -xzf" ;;
esac

# ---- which prebuilt target ------------------------------------------------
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

# ---- what to install ------------------------------------------------------
if [ -z "$MODE" ]; then
  if [ -t 0 ] && [ -t 1 ]; then
    printf '%s\n' "How would you like to install inkrun?"
    if [ -n "$TARGET" ]; then printf '%s\n' "  1) prebuilt binary for $TARGET (fast, no Rust)"; fi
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

# ---- prerequisites --------------------------------------------------------
have curl || die "curl is required"
have tar || die "tar is required"

# ---- install location -----------------------------------------------------
if [ -n "${INKRUN_BINDIR:-}" ]; then
  DEST="$INKRUN_BINDIR"
elif [ "$TERMUX" = 1 ]; then
  DEST="$PREFIX/bin"
elif [ -d /usr/local/bin ] && [ -w /usr/local/bin ]; then
  DEST=/usr/local/bin
else
  DEST="$HOME/.local/bin"
fi
mkdir -p "$DEST" 2>/dev/null || die "cannot create $DEST (set INKRUN_BINDIR to a writable directory)"
[ -w "$DEST" ] || die "$DEST is not writable (set INKRUN_BINDIR)"

TMP="$(mktemp -d 2>/dev/null || mktemp -d -t inkrun)"
trap 'rm -rf "$TMP"' EXIT
trap 'exit 130' INT TERM

put_binary() {
  if have install; then
    install -m 0755 "$1" "$DEST/.inkrun.new"
  else
    cp "$1" "$DEST/.inkrun.new"
    chmod 0755 "$DEST/.inkrun.new"
  fi
  mv -f "$DEST/.inkrun.new" "$DEST/inkrun"
}

# ---- prebuilt -------------------------------------------------------------
install_prebuilt() {
  [ -n "$TARGET" ] || return 1
  ASSET="inkrun-$TARGET.tar.gz"
  say "downloading $ASSET"
  code=0
  curl -fL --progress-bar "$RELEASES/$ASSET" -o "$TMP/$ASSET" || code=$?
  if [ "$code" = 22 ]; then
    say "no prebuilt binary for $TARGET yet"
    return 1
  fi
  [ "$code" = 0 ] || die "the download failed (curl $code); check the network and try again"

  if curl -fsL "$RELEASES/$ASSET.sha256" -o "$TMP/$ASSET.sha256" 2>/dev/null; then
    expected="$(cut -d' ' -f1 "$TMP/$ASSET.sha256")"
    if have sha256sum; then
      actual="$(sha256sum "$TMP/$ASSET" | cut -d' ' -f1)"
    elif have shasum; then
      actual="$(shasum -a 256 "$TMP/$ASSET" | cut -d' ' -f1)"
    elif have openssl; then
      actual="$(openssl dgst -sha256 "$TMP/$ASSET" | sed 's/.*= *//')"
    else
      warn "no sha256 tool found; the checksum was not verified"
      actual="$expected"
    fi
    [ "$expected" = "$actual" ] || die "checksum mismatch, refusing to install"
    say "checksum ok"
  else
    warn "no checksum is published for $ASSET"
  fi

  tar -xzf "$TMP/$ASSET" -C "$TMP"
  [ -f "$TMP/inkrun" ] || die "the archive did not contain inkrun"
  put_binary "$TMP/inkrun"
}

# ---- source ---------------------------------------------------------------
install_source() {
  if ! have cargo; then
    if [ "$TERMUX" = 1 ]; then
      say "Rust is not installed; fetching it with pkg (the only dev tool this script installs)"
      pkg update -y >/dev/null 2>&1 || true
      pkg install -y rust clang make
    else
      die "Rust is not installed. Install it from https://rustup.rs and run this again."
    fi
  fi
  have cargo || die "cargo is still missing after the install"

  if [ -f Cargo.toml ] && [ -d src ] && grep -Eq '^name *= *"inkrun"' Cargo.toml; then
    SRC="$PWD"
    say "building the checkout in $PWD"
  else
    say "fetching the source"
    curl -fL --progress-bar "$TARBALL" -o "$TMP/src.tar.gz" || die "could not fetch the source"
    mkdir -p "$TMP/src"
    tar -xzf "$TMP/src.tar.gz" -C "$TMP/src" --strip-components=1
    SRC="$TMP/src"
    grep -Eq '^name *= *"inkrun"' "$SRC/Cargo.toml" || die "the download is not inkrun"
  fi

  say "building (a few minutes on a phone; cargo shows its own progress)"
  ( cd "$SRC" && RUSTFLAGS="-C target-cpu=native" cargo build --release --locked )
  put_binary "$SRC/target/release/inkrun"
}

DONE=0
if [ "$MODE" = prebuilt ]; then
  if install_prebuilt; then
    DONE=1
  else
    [ -n "$TARGET" ] || say "no prebuilt target matches this machine"
    say "falling back to a source build"
  fi
fi
if [ "$DONE" = 0 ]; then
  install_source
fi

say "installed $DEST/inkrun"
case ":$PATH:" in
  *":$DEST:"*) ;;
  *) say "add it to your PATH: export PATH=\"$DEST:\$PATH\"" ;;
esac
say "start it with: inkrun"
say "then open http://127.0.0.1:8080 and read the desk password in the terminal"
say "data lives in ./data unless INKRUN_DATA_DIR says otherwise"
