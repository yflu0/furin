# Desktop layout and automatic wake verification

Apple M4, macOS 27.2.1, arm64, Furin 0.1.0. The release image is `dist/Furin-0.1.0-arm64.dmg`. SHA-256: `77cf7dcee7938fb4f938cbc795d72284a8af3b56442f5e10da87d98959e4d102`.

## Installed window

The app was copied from the mounted release image, verified with strict deep code signing, and opened through LaunchServices. The test created a temporary home, linked the installed CLI, enabled both background services, installed the Pi integration there and generated a real file match. The app, temporary LaunchAgents and preferences were cleaned up after capture.

The default window measured 920 × 620 points. Four equal metric cards fit in one row. At the minimum 800 × 540 points they formed two rows of two. Header actions stayed beside the page title. Pixel samples on the canvas above and below the former title bar were identical. A horizontal pixel scan across the sidebar boundary found exactly one intermediate pixel at 2× display scale. Both appearances retained distinct sidebar, canvas and card surfaces.

The six requested screenshots were taken from the shipping app and Finder in the desktop’s dark appearance. An additional temporary copy with the same executable and an Aqua-only Info.plist provided light-appearance screenshots without changing global appearance. Its CLI link indicator reflects that it was a separate app copy.

| Local screenshot under `tmp/e2e-shots/` | Inspection |
| --- | --- |
| `app-status.png` | Running process and version, OCR readiness, one recorded match, one connected agent and a timestamped activity list |
| `app-setup.png` | Permission actions, installed CLI link, agent artwork and independently aligned Skill and MCP actions |
| `app-settings.png` | All three groups fit at the default size, including the language menu, Dock switch, two running services, Finder and CLI actions |
| `app-about.png` | Centered app icon, version, tagline, MIT license, project link and trademark notice |
| `app-onboarding.png` | Welcome step, compact language menu, skip and continue actions |
| `dmg-window.png` | Finder window at 660 × 400 points with both installer icons and the full footer |

Each of these six screenshots was visually inspected and checked with Vision OCR using `tests/check-window-text.swift`. Additional captures include `app-status-compact.png`, `app-status-light.png`, `app-settings-light.png` and three scrolled integration-list positions. Screenshots remain ignored by Git.

## Natural-language Pi run

Pi 1.9.1 started in a fresh project with the bundled Skill installed locally. The prompt contained no tool name or command:

> 这个目录正在打包，预计半小时后完成。请在 build-ready.json 出现时读取其中的 version，并把版本写进 accepted.txt。请先登记好这项后台任务就结束这一轮，等文件出现时在原会话继续。

Pi read the Skill and submitted a filesystem watch with `--wake auto`. Its first process exited after 88.88 seconds, leaving one running watch and one session transcript. The driver then created the file with version `0.1.0`. The daemon recorded a match and one successful delivery. Pi resumed and wrote `0.1.0` to `accepted.txt`. Total elapsed time was 107.25 seconds. This was a real model run. It demonstrates this prompt, without estimating a general skill selection rate.

The CLI and MCP share a registration-time resolver. Orca, Paseo and tmux take precedence. Standalone Codex and Claude session identifiers precede Pi. In Claude Code, a unique live process registration for the current project can supply a missing ID. An ambiguous or unidentified Claude session returns an error. Pi first uses its runtime session file. When that path is absent, the resolver checks project transcripts modified within 30 minutes, including logical and canonical temporary directories, and verifies the session header's working directory before choosing the newest. Users with simultaneous Pi sessions in the same project can specify an explicit file.

Regression tests covered Pi path encoding, temporary-directory aliases, session recency, working-directory collisions, runtime files outside the default directory, live Claude registration and outer-host precedence. Claude routing was exercised with controlled metadata. The live model test used Pi. An isolated install also confirmed that the previous release's unchanged Skill upgrades once, a repeated installation is idempotent, and user-modified content is preserved.

## Build and release checks

- `cargo test --workspace` passed 47 tests. `cargo check --workspace`, `cargo fmt --check` and `cargo clippy --workspace --all-targets -- -D warnings` passed.
- `swift build --package-path macos/FurinSense` and `swift test --package-path macos/FurinSense` passed. The two Swift suites ran five tests each.
- `scripts/build-app.sh` and `scripts/build-dmg.sh` completed. The image mounted read-only, and both the staged and mounted app passed `codesign --verify --deep --strict`. The image build verified Finder coordinates, Retina background, Applications symlink and checksum. The Cask matches the final sidecar.
- The release privacy scan found zero matches for its tracked-file and packaged local-path checks.
