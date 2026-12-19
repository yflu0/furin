# Phase 9 verification

Apple M4, macOS 27.2.1, arm64. The local 0.1.0 disk image has SHA-256 `b990a82638c1eb9ab0b5e0d65c1afb9b85db35f0e6c375eb8056841ddfd28c38`. The staged app and the app copied from the read-only image both passed strict deep signature verification. This build uses an ad-hoc signature.

## Live delivery and fallback

| Exercise | Observation |
| --- | --- |
| Live Pi in WezTerm | A real interactive Pi registered a filesystem watch with `--wake auto` and stayed open. After the file appeared, Pi received the event in the same pane and wrote its exact event ID to a receipt file in 21.30 seconds. The outbox recorded one successful primary attempt. |
| Closed WezTerm pane | Registered another file watch with a real Pi transcript as its fallback, then closed the pane before creating the file. The daemon tried the closed pane, resumed the same Pi transcript, and submitted a local completion notification. The receipt file contained the matching event ID. The outbox recorded three attempts, ending in the notification stage, after 19.74 seconds. macOS accepted the notification request. Banner visibility depends on the user's settings. |
| Kitty remote control | Opened a real Kitty window with a private Unix control socket. A filesystem match was delivered in one primary attempt. Reading back the target pane through Kitty's own API returned the exact event ID. The adapter checks the window ID before submitting because Kitty can accept a send request with no matching window. |
| iTerm2 Apple Events | Compiled the shipped AppleScript against the official iTerm2 3.7.10 dictionary. The non-interactive Automation preflight returned `errAEEventWouldRequireUserConsent` on this machine. Delivery to a live iTerm2 session still needs verification with that permission granted. |
| Durable stage transition | The Rust regression test reopened the database between stages, failed the primary route, completed the fallback agent, then failed and retried its notification. The agent ran once. |

The interactive test caught a difference between transport acceptance and task completion. Pi interpreted an earlier printable shell wrapper as an example command. The final delivery labels the message as a continuation for the active agent and encloses the untrusted frame in a shell no-op. A separate attempt encountered a Pi login dialog. Pane delivery requires a prompt ready to receive input. The interactive receipt test used an explicitly selected provider and an idle prompt.

The checks used temporary projects, an isolated daemon and official terminal binaries (WezTerm 20240203 and Kitty 0.51.1). The independent regression tests also cover registration priority, captured endpoints, adapter arguments and preservation of the untrusted event frame.

## Permission refresh and agent configuration

Opened an installed copy from the final DMG, with both LaunchAgents pointing at temporary state. The Chinese Setup page showed screen recording as unauthorized. Clicking Refresh replaced the sense PID while the daemon PID stayed constant. Navigation to About completed in 72 ms during the refresh. The new helper answered status requests. A second refresh inside the cooldown retained the new PID. This exercises a real unauthorized helper restart and status reread. The separate transition after a person grants access in System Settings remains untested.

Created a zero-byte Antigravity MCP configuration under the temporary home. In Setup, clicking Connect wrote a valid `mcpServers.furin` entry and exposed Disconnect. Clicking Disconnect removed the entry and restored Connect. The Chinese upgrade instructions fit below the recording status with the settings button aligned on the right. The local screenshots are `tmp/e2e-shots/app-setup.png` and `tmp/e2e-shots/dmg-window.png`.

The packaged CLI was exercised against six isolated inputs for each of Claude Code, Antigravity, Oh My Pi, Cursor and OpenCode. Empty files, whitespace, empty objects and objects with unrelated fields all supported a connect/disconnect cycle. Invalid JSON and incompatible same-name entries reported conflicts and preserved the original bytes. An unchanged Skill from the previous release upgraded to the current embedded version.

## Release checks

- `cargo fmt --check`, `cargo check --workspace`, `cargo test --workspace` (51 passed) and `cargo clippy --workspace --all-targets -- -D warnings` passed.
- `swift build --package-path macos/FurinSense` and `FURIN_TEST_CLI="$PWD/target/debug/furin" swift test --package-path macos/FurinSense` passed. The 11 Swift tests included GUI status decoding against the actual CLI for zero bytes, whitespace, an empty object and malformed JSON.
- `scripts/build-app.sh` and `scripts/build-dmg.sh` completed. The installer check read back the 660 × 400 Finder layout, icon positions, Retina TIFF, Applications link and mounted app signature. The checksum sidecar and Cask both match the final DMG.
- Scanned tracked files, including both READMEs, for local identifiers, build paths, credential patterns and debug artifacts. Scanned the release app, disk image, checksum and read-only mounted contents for local paths and credential patterns. No matches remained. AWS key markers were matched with their specified uppercase prefix to distinguish lowercase Unicode property names embedded in dependencies.
