# Phase 5 release verification

Built on an Apple M4 Mac mini running macOS 27.2.1 using Cargo 1.100.1, Apple Swift 6.4.2 and Chrome 159.0.8154.108. The app declares macOS 14.0 as its minimum version. All three Mach-O executables are arm64 and report a 14.0 minimum in their load commands. Runtime testing covered the build host.

## Artwork

The ten source files matched the supplied text after adjusting the HTML image paths. Two runs of `scripts/render-assets.sh` produced identical SHA-256 values for all eight derived files. Chrome used a temporary profile, a private DevTools pipe, local file URLs, disabled proxying and a 2× device scale. PNG headers matched the requested dimensions. Both the icon and architecture image have transparent corner pixels. The paper panel inside the architecture SVG is opaque by design. The native `iconutil` decoder extracted all ten standard iconset sizes and scales.

| Asset | Pixels or representations | Bytes | SHA-256 |
| --- | --- | ---: | --- |
| `mac/icon-1024.png` | 1024 × 1024 | 46,120 | `57a66d03eb84b6c60e7ab0269dcb250fe4cc91a0755f92d19f4ee740aa7413a8` |
| `docs/assets/architecture.png` | 2400 × 1080 | 241,099 | `62a6fcdcd37b19e08b387b723031bf7491de6208120cf93914ad01de79dc9eac` |
| `docs/assets/banner-dark.png` | 2560 × 760 | 81,877 | `252615ff03e138afb8d6067155e8e4a0bdaa9e0816815f23d9063c1678b6ee53` |
| `docs/assets/banner-zh.png` | 2560 × 760 | 82,242 | `dd6b6bb0021e58a97517f1b06df0de40229d289f0aa77f0bfa0638d0f2f3ef74` |
| `docs/assets/banner.png` | 2560 × 760 | 80,382 | `9d06dd61405b5fc30bb9b0e28a3a39a33d18ad15db176bf70e7b5085fa671212` |
| `docs/assets/social-preview.png` | 2560 × 1280 | 100,348 | `16ffe04b0c80c48313f26ddafdad0e8d846a923018a6b221b72572150321542f` |
| `packaging/dmg-background.png` | 1320 × 800 | 20,484 | `32d38f34976e72b5e07a081f8ebd78f50351c82653eae1bc56790cb65c6868a7` |
| `mac/Furin.icns` | 10 iconset representations | 193,681 | `2eb2daf7015d1324ebaa9aa1df86e152521422665eefadd9e061be644d274915` |

The banner contains the supplied illustrative terminal session. The README and agent skill contain commands for the shipped CLI.

## App and disk image

`scripts/build-app.sh` built the release workspace and Swift package, bundled the three executables, MV3 extension, app icon, menu bar template and project license, then signed the code locally. The bundle identifier is `sh.furin.app`. The signing check reported `Signature=adhoc` and `valid on disk` with `codesign --verify --deep --strict`. The packaged CLI and daemon reported version 0.1.0 and the helper printed its usage.

| Artifact | Bytes | SHA-256 |
| --- | ---: | --- |
| `FurinSense` | 198,288 | `def0a527f5bbc133db65b1fc9d1a39bef844ca0a01ae092fa077f82c0f8b0775` |
| `furin` | 12,742,448 | `39a4ebf77390eab53fa53a3aa73c6faa263a345008ccdc81848fc60709b6f961` |
| `furind` | 8,937,504 | `5c4bdf1bddb0f5326e4b11654e263f97c8a5c4c8d03d10c869202a8029debe4f` |
| `Furin-0.1.0-arm64.dmg` | 11,300,184 | `7eb5360fd926def71963abe4ca2f407db24f4141bde2cd6ef8dafeaa4c7bcac4` |

The app contains 11 regular files totaling 22,083,569 bytes. Its sorted content manifest has SHA-256 `5be89b368ccc92325311c2131e3e717ca8bbec19187585a23a9dbbb0302b3b41`. Each manifest line contains the lowercase file digest, two spaces, the path relative to `Furin.app`, and a newline.

`scripts/build-dmg.sh` created a compressed read-only UDZO image, verified its internal checksum with `hdiutil verify` and mounted it read-only without opening Finder. Mounted checks verified the app signature, all three entry points, the Applications link target and the exact background PNG bytes. Detach succeeded and the adjacent SHA-256 sidecar passed `shasum -a 256 -c`. The image includes the background in `.background/`; a custom Finder window layout is optional and was omitted. Disk image metadata can change on rebuild, so the checksum identifies this specific image.

## Installed layout and cask

A temporary symlink to the packaged CLI simulated an installation on PATH. The CLI returned the extension directory inside the app, registered its host in a temporary directory and matched a real filesystem probe. The on-demand daemon PID belonged to the packaged `furind`. Isolated GUI LaunchAgents loaded both `Resources/bin/furind` and `MacOS/FurinSense`. The helper answered the doctor check and the daemon socket mode was 0600. Both LaunchAgents were subsequently unloaded. Under the ad-hoc app identity, Screen Recording and Accessibility both reported false.

Homebrew 7.0.20 parsed the cask with its own DSL. Its evaluated URL had the correct arm64 image filename, the SHA-256 matched the local image, and the minimum macOS version evaluated to 14. The app and CLI binary artifacts, launchctl uninstall and state-directory zap were present. The cask remains a publishing template because the local Git repository has no public origin. No remote install or notarization was performed.

## Regression and public-source checks

- Workspace format, check and strict Clippy passed. All 34 Rust tests passed, including installed-path discovery through a symlink and the standalone executable fallback. Swift built and passed all four tests. The local Command Line Tools linker emitted warnings for two missing search directories.
- A case-insensitive `git grep` scan of tracked text and a byte scan of tracked files and the app found no matches for the checked private path, internal identifier, credential or temporary-debug patterns. Literal source URL hosts were reviewed against public standards, upstream registries, loopback fixtures and documentation examples. The Git index excludes the app, image, checksum sidecar and build trees.
- For public distribution, set the cask owner to the release repository, sign with a Developer ID identity, notarize, and update the checksum after stapling. Verify Gatekeeper, TCC grants, toolbar authorization and upgrades on the final signed app at a stable path. The local ad-hoc signature establishes bundle integrity and does not establish a notarized publisher identity.

## Reproduce

```sh
scripts/render-assets.sh
scripts/build-app.sh
scripts/build-dmg.sh
codesign --verify --deep --strict dist/Furin.app
(cd dist && shasum -a 256 -c Furin-0.1.0-arm64.dmg.sha256)
cargo check --workspace
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
(cd macos/FurinSense && swift build && swift test)
```
