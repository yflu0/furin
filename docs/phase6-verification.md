# Phase 6 verification

Tested the arm64 release on an Apple M4 Mac mini running macOS 27.2.1. The bundle targets macOS 14 and retains its existing helper identity, `sh.furin.app`. The GUI module uses AppKit and SwiftUI from the system.

## Desktop and background behavior

| Exercise | Observed result |
| --- | --- |
| Launch from Finder's launch mechanism | With the packaged daemon and headless helper already running, `open dist/Furin.app` opened one **Furin Settings** window. The app exposed a wind chime status item and all four sidebar pages to Accessibility. |
| Status and cancellation | A temporary filesystem watch appeared with its ID, condition, probe, state and deadline. Its samples appeared in Recent activity. Clicking Cancel changed its persisted state to `cancelled`. Refresh displayed a newly registered watch. |
| Close and reopen | Closing the window left zero windows and one menu bar item. Opening the bundle again, launching a second GUI executable directly, and choosing **Open Furin Settings…** each restored the window in the original process. |
| Quit during a watch | Choosing **Quit Furin** ended the GUI. Both original background PIDs remained alive. Creating the watched file afterward changed the second job to `matched`. The test then stopped its own daemon and helper. |
| Passive checks | An offline status request returned null service snapshots and left the temporary state directory absent. Window polling stops on close or minimize. Activity rows contain metadata; external observation payloads are omitted. |
| LaunchAgents | In an isolated LaunchAgent directory, the packaged CLI installed and loaded both agents. Uninstall removed both plists and unloaded both labels. |

The GUI test used a disposable home and explicitly isolated Codex, Pi, OpenCode and Furin paths. The Accessibility driver inspected only the test app. Privacy grants and the everyday LaunchAgents were left in place. The CLI routing tests cover an empty argument list, LaunchServices process arguments, headless commands and invalid commands. The main executable has no direct link to SwiftUI or the settings module. The GUI-only entry point is exported by the separately signed settings library.

## Agent integration checks

The following controls were exercised through the packaged GUI. After each Connect and Disconnect, the packaged CLI independently read the resulting state. The CLI integration tests also repeated both operations and checked that unrelated skills, files, servers, TOML comments and settings survived.

| Setup row | Skill | MCP |
| --- | --- | --- |
| Claude Code | Connect / disconnect passed | JSON round trip passed |
| Codex | Connect / disconnect passed | TOML round trip passed |
| Antigravity | Connect / disconnect passed | JSON round trip passed |
| Pi | Connect / disconnect passed | Standard JSON snippet verified |
| OMP (Oh My Pi) | Connect / disconnect passed | JSON round trip passed |
| OpenCode | Connect / disconnect passed | OpenCode JSON round trip passed; commented configuration preserved in manual mode |
| Cursor (Grok Build) | Connect / disconnect passed | JSON round trip passed |
| Other | Connect / disconnect passed | Standard JSON snippet verified |

The CLI suite also checked standard locations, row order, the `agents` and `grok-build` aliases and status reads in an empty home. Pi and Other expose a copyable MCP entry for manual use. The smoke test verified its contents without replacing the desktop clipboard. Detection describes local configuration or executable presence. Client-side loading by third-party applications was outside this run.

## Build and image checks

- `cargo check --workspace`, `cargo test --workspace` (39 tests) and `cargo clippy --workspace --all-targets -- -D warnings` passed. SwiftPM built the helper and settings library and passed all nine tests. The local tools emitted linker warnings for two unused search directories.
- `scripts/render-assets.sh` rendered the eight supplied SVGs with local Chrome. Each PNG decoded at 64 × 64 with a transparent corner and an opaque center. All eight packaged PNGs matched the rendered files byte for byte.
- `scripts/build-app.sh` assembled the app with its icon, menu bar template, agent artwork, Chrome extension, both Rust executables and the Swift executable and library. `codesign --verify --deep --strict dist/Furin.app` passed.
- `scripts/build-dmg.sh` created a compressed, read-only image, checked its checksum, mounted it, verified the bundled signature, binaries, GUI library, background and Applications link, and detached it. The checksum sidecar and cask match the final image.

| Artifact | Bytes | SHA-256 |
| --- | ---: | --- |
| `Furin-0.1.0-arm64.dmg` | 11,446,654 | `6e4299dba9e55ced3f236f030628ecb66a0e76998ca5bcf7c61b65803ab0fd09` |

The source and bundle scan covered local user paths, private identifiers, common credential formats and debug remnants. It found zero matching files. The app, disk image and build trees are excluded from version control.

Public distribution still needs the final GitHub owner, Developer ID signing, notarization and a Gatekeeper and permission check on the released build. This run used an ad-hoc signature on macOS 27; the minimum supported macOS 14 remains a separate runtime check.
