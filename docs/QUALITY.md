# Quality

inkrun is a small program with a high bar. This is the plan that holds it, and the record of what was checked.

## The bar

1. **Correct before clever.** Bounded inputs, explicit errors, no panics on anything a stranger can send.
2. **No unsafe code.** Everything is safe Rust; the only C is SQLite, through `rusqlite`.
3. **The database is the source of truth.** Parameterised SQL only, one transaction per write that must be atomic, WAL, foreign keys, indexes that match the queries.
4. **Nothing a stranger sends is trusted.** Every header, path, form field, upload and Markdown body is validated, escaped or rejected.
5. **Fast because it is small.** No web framework, no template engine, no JavaScript library, no per-request allocations that are easy to avoid, streaming file responses, a bounded worker pool, keep-alive.
6. **Portable.** Linux (musl), Android/Termux and Windows are built by CI from the same source.
7. **Honest.** No invented numbers, no fake states, no success message without the work behind it.

## How it is held

- `cargo fmt`, `cargo clippy --all-targets -- -D warnings`, `cargo test` in CI on every push.
- Unit tests for the Markdown renderer (including XSS), the crypto against published vectors, the HTTP form and multipart parsers, the date arithmetic, the URL and slug helpers, and the database round trip.
- A live smoke test of every route and of the admin, comment, account, upload and preview flows against a running server.
- Three independent audit rounds by fresh-context reviewers with different charters (security, performance, correctness, presentation), each finding fixed or answered on the record.
- The Hallmark design sweep (`sloplint`) at 1280, 1440, 1920 and 375 pixels.

## The record

Three audit rounds by fresh-context reviewers with different charters, against the complete code:

**Round 1, security and performance.** Two reviewers. 57 findings. Everything fixable from the report was fixed: PBKDF2's inner loop was made allocation-free and its key pads are computed once; the response path no longer copies bodies twice and streams files in 64 KB chunks; a body-size bound per route; duplicate and malformed `Content-Length` refused; a total header deadline; rightmost `X-Forwarded-For` (or Cloudflare's own header) instead of the spoofable leftmost; `safe_next` for redirects; control characters stripped from header values; rate-limit buckets no longer wiped; a password change ends other sessions; `LIKE` metacharacters escaped; list queries no longer fetch whole post bodies; missing indexes added; tag writes in one transaction.

**Round 2, presentation and correctness.** Two reviewers. 63 findings. Fixed among them: nested forms in the editor (the delete button now owns its own form), two `h1`s per article (body headings step down and a repeated title is dropped), the mobile letters rule, 44px hit areas on small links, the `.lead` class collision that stretched every lead paragraph, the multipart slice that could panic the process, a body deadline separate from the header deadline, protocol errors answered with their real status, the newest comments shown instead of the oldest 200, a republished story getting a new date, RSS honouring `INKRUN_BASE_URL`, a bad edit id returning 404 instead of opening the new-story editor, XML-invalid characters dropped from the feed, HTTP `Date` in IMF-fixdate, `Host` required and unique, every `Cookie` header read, and single-escaped image alt text.

**Round 3, black-box attack and packaging.** Two reviewers, one probing the running server with curl, one reading the installer, CI, license and docs. The black-box run's real findings were fixed: forwarding headers are trusted only when `INKRUN_TRUST_PROXY=1`, cross-site form posts are refused by `Origin`/`Sec-Fetch-Site`, display names are cleaned of control and zero-width characters and the editor's name is reserved by skeleton, RSS is no longer publicly cached for long, and the connection queue is bounded. The packaging review's real findings were fixed too: the piped source install now unpacks the repository tarball instead of a hand-kept file list, checksums are verified or honestly skipped, Termux gets `rust clang make`, the PATH and writable-prefix cases are explained, `cargo ndk` gets one target, the Windows build is statically linked, `Cargo.toml` has an `include` list, and the real OFL text is served by the binary at `/static/fonts/OFL.txt`.

Known and deliberate limits: uploads are validated by magic bytes and served with `nosniff` rather than re-encoded; a multipart file part is buffered in memory under the 9 MB route cap; lists are capped at a few hundred rows with no pagination; dates are shown in UTC; a determined slow-connection flood can still exhaust the worker pool (a reverse proxy in front is the documented deployment); and a database error surfaces as an empty page in a few read paths rather than a 500. All are listed here rather than hidden.

## Running the checks

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
# and, against a started server:
INKRUN_ADMIN_PASSWORD=... sh scripts/smoke.sh
```
