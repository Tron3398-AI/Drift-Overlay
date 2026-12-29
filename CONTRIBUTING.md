# Contributing to Drift Overlay

A good first change is a parser test for a launcher log format. Invent the names, timestamps and chat lines. Keep real logs, player notes, API responses and keys off GitHub.

From the repository root, run

```sh
cargo test --locked --manifest-path crates/core/Cargo.toml
cd apps/desktop
npm ci
npm run build
cargo test --locked --manifest-path src-tauri/Cargo.toml
```

For UI changes, check the browser demo with several sort orders. Include the operating system, launcher type and the checks you ran in your pull request. Keep profile lookups user-initiated.
