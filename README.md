# inkrun

A fast, self-hosted newspaper blog in Rust. One small binary, one SQLite file, a broadsheet front page, a writing desk and an open margin for readers.

Made for Termux on an Android phone, and just as happy on a laptop or a small server.

```sh
curl -fsSL https://raw.githubusercontent.com/thisisforlearn/inkrun/main/install.sh | sh
```

That is the whole install. The script picks the prebuilt binary for your machine, or builds from source with `-C target-cpu=native` when you ask it to (or when there is no prebuilt binary). It never downloads an unrelated dev tool.

## The paper

![The front page](browser-images/front-1440x900.png)

![A story and its margin notes](browser-images/article-1440x900.png)

![The editor's desk](browser-images/desk-1440x900.png)

## What is in it

- **A real paper.** A masthead, a lead story above the fold, a front page with sections, an archive, tags, a search, and an RSS feed.
- **A writing desk.** `/admin` with a Markdown editor, a live preview, drafts, publish, tags, media uploads and comment moderation.
- **A margin.** Anyone can comment. Readers can also make an account (name and password) and comment under it.
- **One binary.** The CSS, the JavaScript, the favicon and the four font subsets are compiled in. There is nothing to copy beside the executable.
- **Almost no dependencies.** The HTTP server is written on `std::net`; the only crates are `rusqlite` (SQLite) and `getrandom` (the OS random source).
- **A small footprint.** SQLite in WAL mode, a bounded worker pool, keep-alive, request size limits, and a release profile with fat LTO, one codegen unit and stripped symbols.

## Install

### One line

```sh
curl -fsSL https://raw.githubusercontent.com/thisisforlearn/inkrun/main/install.sh | sh
```

By default it uses a prebuilt release for your platform. To choose explicitly:

```sh
# prebuilt: no Rust, no compiler, nothing else downloaded
curl -fsSL https://raw.githubusercontent.com/thisisforlearn/inkrun/main/install.sh | INKRUN_INSTALL=prebuilt sh

# from source, tuned to this CPU
curl -fsSL https://raw.githubusercontent.com/thisisforlearn/inkrun/main/install.sh | INKRUN_INSTALL=source sh
```

Prebuilt assets exist for Linux x86_64 and aarch64 (static musl), Android/Termux aarch64, armv7 and x86_64, and Windows x86_64. Anything else (macOS, 32-bit x86 Linux, other chips) needs Rust and builds from source.

On Windows, either `cargo install --path .` or download `inkrun-x86_64-pc-windows-msvc.tar.gz` from the releases and unpack it with `tar -xzf` (it holds `inkrun.exe`).

The source build uses:

```toml
[profile.release]
opt-level = 3
lto = "fat"
codegen-units = 1
panic = "abort"
strip = "symbols"
```

plus `RUSTFLAGS="-C target-cpu=native"` on the machine that builds it. The prebuilt binaries use the same profile, but a generic CPU target, because one binary has to run on many phones.

### Termux

```sh
pkg update
pkg install curl
curl -fsSL https://raw.githubusercontent.com/thisisforlearn/inkrun/main/install.sh | sh
inkrun
```

The prebuilt Android binaries are built by GitHub Actions with the Android NDK. If no release exists for your phone yet, the script falls back to `pkg install rust` and a native build. That is the only dev tool it ever fetches.

### From a checkout

```sh
cargo build --release
./target/release/inkrun
```

On Windows: `cargo build --release` then `target\release\inkrun.exe`.

## Run

```sh
inkrun
```

Open <http://127.0.0.1:8080>. On the first run the paper prints the desk password in the terminal (or uses `INKRUN_ADMIN_PASSWORD` if you set it). The desk is at `/admin`; change the password at `/account`.

The database and uploads live in `./data` unless you set `INKRUN_DATA_DIR`. Everything is in one SQLite file (`data/inkrun.db`) plus `data/media/`. Start inkrun from a writable directory (or set `INKRUN_DATA_DIR` to one) when the binary itself lives in `/usr/local/bin`.

### Configuration

| Variable | Default | What it does |
| --- | --- | --- |
| `INKRUN_ADDR` | `127.0.0.1:8080` | Address to listen on. Use `0.0.0.0:8080` on a LAN. |
| `INKRUN_DATA_DIR` | `./data` | Where the database and media live. |
| `INKRUN_SITE_NAME` | `inkrun` | The paper's name, in the masthead and the desk. |
| `INKRUN_TAGLINE` | `A one-person paper, set from a phone.` | The line under the nameplate. |
| `INKRUN_ADMIN_PASSWORD` | generated | The first desk password, used only when there is no account yet. |
| `INKRUN_SECURE_COOKIES` | off | Set to `1` when the site is served over HTTPS. |
| `INKRUN_BASE_URL` | from the request | The public address, for correct canonical and feed links behind a tunnel. |
| `INKRUN_TRUST_PROXY` | off | Set to `1` only behind a reverse proxy or tunnel, so the client address comes from its headers. |

### On a phone

- Run it inside `tmux` (or wire it into `termux-services`) so it survives a closed terminal.
- `mkdir -p data && chmod 700 data` once: the database holds password hashes and live sessions.
- `termux-wake-lock` keeps Android from sleeping the tunnel.
- Back up `data/` like you would any paper's archive.

### Through a tunnel

With Cloudflare Tunnel, point the tunnel at `http://127.0.0.1:8080` and keep the server bound to localhost. Set `INKRUN_SECURE_COOKIES=1` and `INKRUN_TRUST_PROXY=1` when the public URL is HTTPS, and `INKRUN_BASE_URL=https://your.name` so the feed and canonical links do not depend on the Host header. Tailscale Serve works the same way.

## Writing

The desk's Markdown covers headings, bold, italic, inline code, fenced code, blockquotes, lists, horizontal rules, links, and images from `/media`.

Upload a picture in **Media**, copy its path, and put it in a story:

```md
![A press in the afternoon](/media/1a2b3c4d5e6f7081.png)
```

Only images served by this site are accepted in stories: no third-party trackers in the paper.

Comments are plain text, escaped, and moderated from **Comments** in the desk.

## The design

The paper is set in Zilla Slab and Spectral (both SIL Open Font License), on newsprint stock with warm black ink, hairline column rules, a double rule at the major breaks, and one dried-brick signal for links. No rounded cards, no shadows, no gradient. The margin beside a story is where readers' notes are printed.

## Project layout

```
src/
  main.rs    entry, configuration, help
  app.rs     routing, handlers, assets, uploads, rate limits
  http.rs    the HTTP/1.1 server, forms, multipart, cookies
  db.rs      SQLite pool, schema, every query
  auth.rs    SHA-256, HMAC, PBKDF2, passwords, tokens
  md.rs      the safe Markdown renderer
  views.rs   the HTML: paper, desk, account pages
  util.rs    escaping, URLs, slugs, dates
static/
  style.css  the whole design, one file
  app.js     preview, confirmations, copy buttons
  fonts/     four woff2 subsets and the OFL text
.github/workflows/
  ci.yml      fmt, clippy, tests
  release.yml prebuilt binaries for Linux (musl), Android/Termux and Windows
install.sh   the one-line installer
```

## Notes on safety

- Passwords are stored as PBKDF2-HMAC-SHA-256 with a per-user salt and 600,000 iterations, so a login takes a moment on a phone by design.
- Sessions are random 256-bit tokens in `HttpOnly`, `SameSite=Lax` cookies, with a CSRF token per session and the option of `Secure` cookies behind HTTPS.
- Uploads are limited by size and accepted only when their magic bytes are a real PNG, JPEG, GIF, WebP or AVIF; media is served with a fixed type and `nosniff`.
- The Markdown renderer never passes raw HTML through, and only links with an ordinary scheme or a same-site path survive.
- No third-party script, font CDN or tracker is loaded by any page.

## Quality

The bar, how it is held, and the audit log are in [docs/QUALITY.md](docs/QUALITY.md).

## Development

```sh
cargo fmt
cargo clippy --all-targets -- -D warnings
cargo test
cargo build --release
```

The tests cover the Markdown renderer against XSS, the crypto against the RFC vectors, the HTTP form and multipart parsers, the date arithmetic, and the database round trip. A live smoke test of every route (and the desk, when the password is set) runs against a started server:

```sh
INKRUN_ADMIN_PASSWORD=your-password sh scripts/smoke.sh
```

## Author

**Vaibhav** (legal name), the one-person paper.

- GitHub: [github.com/thisisforlearn](https://github.com/thisisforlearn)
- Hugging Face: [huggingface.co/neko-i-am-a-cat](https://huggingface.co/neko-i-am-a-cat)
- GitLab: [gitlab.com/neko-meow](https://gitlab.com/neko-meow)

## Where the code lives

The official places where the code is available:

1. **GitHub**: <https://github.com/thisisforlearn/inkrun> (the most up to date)
2. **GitLab**: <https://gitlab.com/neko-meow/inkrun>
3. **By email request**, in this order:
   - a. nekomeowpurr@proton.me
   - b. nekosite@proton.me (backup)

Ideas and suggestions are welcome at the same addresses.

## License

GNU General Public License, version 3 or later. See [LICENSE](LICENSE).

```
inkrun
Copyright (C) 2026 Vaibhav
```
