# WordR

A WordPress-style CMS on Laravel for Rust, server-rendered (no Node frontend).

- `src/wordr/` — data layer on the `wordr_*` tables, laid out like WordPress's schema.
- `src/plugins.rs` — Rhai plugin engine. `src/themes.rs` — MiniJinja themes.
- `src/http/handlers/` — front end, admin, REST API. `resources/admin/` — admin templates.
- `stubs/` — files written by `create-theme` / `create-plugin`; `stubs/theme` is also the built-in theme.
- Runtime-built SQL goes through `wordr::sql` with bound `?` values; never format input into SQL.
- Verify with `cargo test`, `cargo clippy --all-targets` and `node tests/editor.js`.
- Framework docs: use the `writing-laravel-rust-apps` skill under `.agents/skills/`.
