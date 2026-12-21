English | [简体中文](README-zh.md)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/banner-dark.png">
  <img src="docs/assets/banner.png" alt="Furin, a local watch and wake daemon for macOS" width="100%">
</picture>

# Furin

[![CI](https://github.com/yflu0/furin/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/yflu0/furin/actions/workflows/ci.yml) [![Release](https://img.shields.io/github/v/release/yflu0/furin)](https://github.com/yflu0/furin/releases/latest) [![License](https://img.shields.io/github/license/yflu0/furin)](https://github.com/yflu0/furin/blob/main/LICENSE)

Furin lets an agent hand a condition and deadline to a local daemon. For example, a build may finish after the agent's turn ends. Furin can watch its status file, a background Chrome tab or a selected Mac window, then send the result to the originating session. Sampling runs locally without model calls. The originating agent can disconnect after registering a watch.

## Choose a signal

| Tier | Use when | Typical condition |
| --- | --- | --- |
| 1 · HTTP, command, filesystem, process | An API, exit code, output file or process exposes the state directly. | `json($.ready) == true`, `exit == 0`, `exists()` |
| 2 · Chrome | The status is only available inside a signed-in web page. Read a selector or same-origin JSON in the selected tab through MV3 or loopback CDP. | `text contains "Complete"` |
| 3 · AX and visual | The state is in a Mac window. Try accessibility text, then crop around a stable OCR anchor if needed. | `text contains "Build Succeeded" && stable(2s)` |

![Furin architecture showing probes, the local daemon and perception helper, and wake destinations](docs/assets/architecture.png)

## Install

V0.1 targets **Apple Silicon, macOS Sonoma 14 or later**, and Chrome/Chromium for browser observations. Filesystem and command watches work without browser integration or screen recording permission.

**DMG.** Download the disk image and its checksum file into the same directory, then run the commands below. [v0.1.1 release](https://github.com/yflu0/furin/releases/tag/v0.1.1)

```sh
shasum -a 256 -c Furin-0.1.1-arm64.dmg.sha256
open Furin-0.1.1-arm64.dmg
```

For an ad-hoc signed build, if macOS blocks the first launch after you verify the checksum, choose **Open Anyway** for Furin in System Settings → Privacy & Security.

Drag `Furin.app` to Applications and eject the image. Double-click Furin to open the setup guide. Settings controls the interface language and Dock icon. Close the window to keep the wind chime in the menu bar. Quitting the menu bar app leaves background watches running. Setup can install the CLI link in `~/.local/bin`. Add the following to your shell profile if you want it on PATH.

```sh
export PATH="/Applications/Furin.app/Contents/Resources/bin:$PATH"
furin --version
furin service install
furin doctor --json
```

**Source.** Install Rust, the Apple Command Line Tools and a Swift 6 toolchain and `uv` (for the dmgbuild installer layout). From the checkout, run the commands below. The app build uses the committed artwork. Rendering artwork changes additionally requires Google Chrome and Node.js 20 or later.

```sh
scripts/build-app.sh
scripts/build-dmg.sh
```

The outputs are in `dist/`. Local builds default to ad-hoc signing. A distributor can set `CODESIGN_IDENTITY` for a Developer ID build and notarize the final artifact before publication.

Before uninstalling, open **Settings → Uninstall & Cleanup**. From a terminal, preview the same inventory with `furin cleanup --dry-run` and apply it with `furin cleanup --yes`. Add `--json` for per-item results. Exit code 3 indicates a failure. After cleanup, quit Furin, move the app to the Trash and remove the Chrome extension in the browser if installed.

## CLI quick start

Try an immediate probe and a bounded inline wait from the checkout.

```sh
furin probe fs Cargo.toml --json
furin wait fs Cargo.toml --until 'exists()' --timeout 5s --json
```

For a longer build, register a job and keep its returned ID. The following wakes the session identified by the submitting environment when the result file appears.

```sh
furin watch fs build/result.json --until 'exists()' --every 5s --timeout 2h \
  --wake auto --cwd "$PWD"
```

Use `furin get ID`, `furin logs ID` or `furin cancel ID`. A wait exits with 0 on match, 2 on timeout and 3 on error. Durable watches can resume Claude Code, Codex, OpenCode or Pi, write to tmux, post a webhook, invoke a shell receiver or send a macOS notification. Deduplicate deliveries by `event_id`. [CLI workflows](skills/furin/SKILL.md)

## Wait or watch: where does the result appear?

For a wait of a few minutes, up to ten minutes, use `furin wait`. The local probe consumes zero model tokens while waiting. Its result returns directly to the conversation that made the call. Agents in any terminal or desktop GUI can keep their window open.

For longer work, register `furin watch --wake auto`, keep the job ID and end the turn. Registration captures the live destination and any identifiable underlying agent session. The MCP form is `"wake":[{"kind":"auto"}]`.

| Where the watch starts | Where the event goes |
| --- | --- |
| Orca Chat, Paseo, tmux, WezTerm, Kitty or iTerm2 | `orca:`, `paseo:`, `tmux:`, `wezterm:`, `kitty:` and `iterm2:` target the original chat, pane or session. Keep the agent open. If the live delivery fails, Furin resumes the captured agent headlessly and sends a macOS notification on completion. With no resumable session, it sends the notification directly. |
| Rex, macOS Terminal and other ordinary terminals | An identified Pi, Codex, Claude Code or OpenCode session can resume in the background and write its results to disk. The open interactive screen does not refresh. You can leave the agent after registration, or start it inside tmux for in-place delivery. |
| Standalone Antigravity, Cursor or T3 Code desktop GUI | These chat surfaces expose no public input API for Furin. Use `wait` for short tasks. For longer ones, use `watch --wake notify` and return to the app on notification. |

Auto checks Orca, Paseo, tmux, WezTerm, Kitty and iTerm2 in order, followed by standalone agent sessions, then notification. Kitty requires remote control and a local `KITTY_LISTEN_ON` endpoint. iTerm2 requires permission for targeted Apple Events. The terminal CLI must be available to the daemon. Keep the destination pane dedicated to the agent, with its prompt ready for input. A login dialog or another foreground program can consume the submission. If the pane has returned to a shell, the submitted line is inert. Acceptance by a terminal does not confirm that a model acted. Explicit destinations retain single-target delivery.

Pi supplies `PI_SESSION_FILE` at runtime. In a standalone terminal without that variable, Furin can use the latest valid transcript for the project modified within 30 minutes. Specify `pi:<session-file>` when several sessions share a directory. MCP servers must inherit the registering session environment. macOS notification permissions and Focus settings govern whether banners appear.

## MCP and agent skills

`furin mcp` speaks MCP on stdin/stdout. Run `furin mcp install` to print a JSON client fragment. To preview a Codex config merge and install the embedded skill, use the following.

```sh
furin mcp install --target codex --dry-run
furin mcp install --target codex
furin skill install --target agents
```

Setup lists Claude Code, Codex, Antigravity, Pi, Oh My Pi, OpenCode, Cursor (Grok Build) and the shared Agent Skills directory. Connect or disconnect each supported Skill or MCP entry independently. The CLI exposes the same state with `furin skill status --json` and `furin mcp status --json`. For example, `furin mcp uninstall --target codex` removes the matching Furin entry. Empty JSON configuration files can be connected directly. For OpenCode JSONC with comments or trailing commas, Setup provides a snippet to merge manually. Pi uses the Skill and CLI. Other Agents can install the shared Skill and copy the standard MCP configuration.

The server offers `furin_probe`, `furin_wait` (up to 10 minutes), `furin_watch` (up to 24 hours), `furin_list`, `furin_status`, `furin_logs`, `furin_cancel`, `furin_windows`, `furin_locate`, `furin_tabs` and `furin_doctor`. For a single MCP sample, call `furin_probe` with `{"probe":{"kind":"fs","path":"/tmp/build-result.json"}}`. Results expose `structuredContent.data` and `untrusted: true`.

After installing the Skill and services, try asking your agent: “When packaging finishes and build-ready.json appears, read its version and write it into accepted.txt. Register the task now, then continue when it finishes.” The request needs neither the tool name nor a Pi session argument.

## Chrome and Mac windows

1. Run `furin extension install`. In `chrome://extensions`, enable Developer mode and load the returned `extension_dir` unpacked.
2. Copy its extension ID and run `furin extension install --extension-id "$EXTENSION_ID"`. Select the Furin toolbar action on the tab you want to observe.
3. Run `furin probe browser --list-tabs --json`, then `furin probe browser --target-id "$TAB_ID" --selector '#status' --json`. For a dedicated debugging profile, use `--cdp auto` or a loopback endpoint.

For native windows, run `furin service install` to load the independent helper. In System Settings → Privacy & Security, grant the installed app **Screen & System Audio Recording** for visual watches and **Accessibility** for AX. Use `furin doctor` to check the helper's permissions. Discover a window with `furin windows --json` and locate text with `furin locate --window "$WINDOW_ID" --text "Status"`. A blocked visual watch suspends while its deadline continues.

After replacing an ad-hoc build, an enabled Screen Recording switch can refer to the old copy. In System Settings → Privacy & Security → Screen & System Audio Recording, remove the old entry with −, add the installed copy with +, then click Refresh in Furin. macOS caches capture authorization in the running process. Refresh can restart the sense helper and reread its permissions while the watch daemon continues running.

## Security and storage

The daemon uses same-user Unix sockets with mode 0600. SQLite WAL records job state, fingerprints and delivery metadata. Private job specifications are encrypted with a key in the private state directory. Protect backups of `~/.furin` as well as the live directory. Use trusted read-only commands and endpoints. A user-selected webhook or wake adapter can send data outside the machine.

Wake prompts frame external observations inside `<<<FURIN_DATA … FURIN_DATA>>>`. Treat page text, OCR and command output as data. A receiver should act only on the condition and destination chosen when the job was created.

Screen and page observations are processed locally, including Vision OCR. Matched browser fetches can pass a bounded artifact filename to the chosen recipient. Pending values are encrypted and cleared after all targets acknowledge. Explicit webhooks and resumed agents may send data according to their configuration. [MIT license](LICENSE)

## Roadmap

V0.1 covers the local macOS daemon, Swift perception helper, Chrome drivers, CLI and MCP server. Safari, Firefox BiDi and a Linux core are future design targets. Distribution follow-up includes notarization and testing packaged upgrades on macOS 14. [Design](docs/design.md) · [Contributing](CONTRIBUTING.md) · [Changelog](CHANGELOG.md)
