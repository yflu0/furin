# Changelog

## [0.1.3] - 2026-12-21

- Fixed a race after `launchctl bootout` that could report `cannot identify socket peer` when the daemon was shutting down. Cleanup now handles closing and stale `furin.sock` sockets and removes `~/.furin` on the first pass.
- Fixed **Quit Furin** getting stuck while the cleanup result sheet was open. Quitting after cleanup now removes the settings lock and prevents preference files from reappearing.
- Fixed cleanup details collapsing to zero height in the result sheet. Short lists fit their contents, and longer lists of items needing attention can be scrolled.
- Added `~/Library/Caches/FurinSense` to the cleanup preview and removal steps. Running cleanup again reports the cache as absent.

## [0.1.2] - 2026-12-21

- Download and install updates from About or the menu bar. Furin shows download progress, supports cancellation, verifies the GitHub Release DMG against its SHA-256 checksum, checks the app identity, version and signature, then atomically moves the new app into place and relaunches it. If the move fails, Furin restores the previous app.
- On startup and status refresh, Furin detects an older running daemon, reloads the managed furind and FurinSense services, and repairs an installed CLI link that points to an older copy.
- Before uninstalling, use Settings → Uninstall & Cleanup to review and confirm removal of Furin data and integrations. From the CLI, preview with `furin cleanup --dry-run`, apply with `furin cleanup --yes`, and add `--json` for per-item results. Cleanup preserves other apps, skills and MCP entries.
- Refreshed all eight agent icons with official artwork and light and dark appearance support, including the official Codex variants.
- Moved Check for Updates and the setup guide into About, removed the persistent header button and duplicate cards, and aligned the language picker and other right-hand controls in Settings.

## [0.1.1] - 2026-12-19

- Added manual update checks in Settings and the menu bar, with release notes and an Apple Silicon DMG download when available.
- Fixed loading Simplified Chinese resources when the system language is English.
- Split SwiftUI settings views into smaller expressions for compatibility with the Xcode 26.3 type checker.
- Added GitHub Actions CI and tag-triggered DMG release publishing, with repository privacy checks before distribution.

## v0.1.0

- Added local HTTP, command, filesystem and process probes with a condition DSL, deadlines, confirmation and cooldown.
- Added durable watches with SQLite WAL, a transactional delivery outbox, crash recovery and macOS power assertions.
- Added Chrome Native Messaging and loopback CDP observations, including background tabs and same-origin JSON.
- Added independently supervised window capture, accessibility reads, anchor-relative OCR and native notifications.
- Added CLI, stdio MCP tools, embedded agent skills, client configuration installers and wake adapters.
- Added arm64 app assembly, local signing, verified DMG generation, a Homebrew cask template and bilingual installation instructions.
- Added native menu bar settings, live watch status and per-client Skill and MCP connection management.
