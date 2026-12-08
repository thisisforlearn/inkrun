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

Fill in when the rounds close.
