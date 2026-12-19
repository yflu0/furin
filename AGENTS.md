# Furin — Repository Engineering Guide

## Project Overview
**Furin** is an open-source, Apple Silicon macOS-native asynchronous watch & wakeup daemon for AI agents (*Silent until the wind moves. Zero tokens while waiting.*).

- Read `docs/design.md` before making architectural changes.
- **V0.1 Scope**: Apple Silicon macOS (`aarch64-apple-darwin`, macOS 14+) + Chrome/Chromium (MV3 Native Messaging extension + CDP direct). Keep `Probe` and `BrowserDriver` traits cleanly abstracted for Safari, Firefox (WebDriver BiDi), and Linux core in V0.2+.
- **Public Open-Source Hygiene**: Never include private company names, internal URLs, internal tool names, personal identifiers, tokens, or secrets anywhere in code, tests, docs, comments, or commit messages.

## Tech Stack & Boundaries
- **Rust (`crates/`)**: Core daemon (`furind`), Condition DSL, SQLite WAL + transactional outbox, Tier 1 probes (`http`, `cmd`, `fs`, `proc`), Tier 2 browser drivers (Native Messaging bridge + CDP), wake adapters, stdio MCP server, and CLI (`furin`).
- **Swift (`macos/FurinSense/`)**: Thin, stateless native macOS helper compiled with Swift Package Manager (`swift build`) and packaged inside `Furin.app`. Handles `ScreenCaptureKit`, Apple Vision OCR, `AXUIElement`, and macOS notifications via Unix domain socket JSON-RPC defined in `proto/sense-rpc.schema.json`. Never launch `FurinSense` via `fork/exec` from Rust (preserve independent macOS TCC attribution via `launchd`).
- **Chrome Extension (`extension/chrome/`)**: Minimal, auditable, strictly read-only Manifest V3 extension talking to `furin bridge-nm` via Chrome Native Messaging.

## Engineering Rules
- **Verify every change**: Run `cargo test` for Rust changes and `swift build` / `swift test` in `macos/FurinSense` for Swift changes before reporting completion.
- **Security by default**:
  - Unix domain socket `~/.furin/furin.sock` must be `0600` and verify peer UID.
  - All probes are strictly read-only (no clicks, keystrokes, or mutating form submits).
  - External observed data in wakeup messages must be wrapped in `<<<FURIN_DATA ... FURIN_DATA>>>` with `untrusted: true`.
  - Never log or persist `Authorization`, `Cookie`, or secret values in SQLite or logs.
- **Git**: Commit clean, scoped units with clear English Conventional Commit messages (`feat:`, `fix:`, `docs:`, `chore:`). Do not push unless explicitly requested.
