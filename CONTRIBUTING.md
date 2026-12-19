# Contributing to Furin

Start with the repository guide and design before changing probe contracts, persistence or process boundaries. [Engineering guide](AGENTS.md) · [Design](docs/design.md)

Use an Apple Silicon Mac for the native helper and release checks. Rust and Swift 6 are required. Run the following from the repository root.

```sh
cargo fmt --all -- --check
cargo check --locked --workspace
cargo test --locked --workspace
cargo clippy --workspace --all-targets -- -D warnings
(cd macos/FurinSense && swift build && swift test)
```

For desktop changes, use the test-owned windows, loopback HTTP fixture and temporary Chrome profile. Record OS and tool versions with measurements. Keep desktop captures, private URLs, account names, credentials and real agent session IDs out of issues and commits. [Desktop checks](docs/phase4-verification.md)

The editable artwork lives in `mac/` and `docs/assets/src/`, with the architecture drawing in `docs/assets/architecture.svg`. Run `scripts/render-assets.sh` after a source change and include the corresponding rendered assets. Use an installed Google Chrome or set `CHROME_BIN` to its executable. No network assets or npm packages are required.

Keep commits focused and use English Conventional Commit subjects. Describe the user-visible change, how to reproduce it and the checks run in the pull request.

## Preparing a release

1. Set the workspace and app versions together. Build the app with `scripts/build-app.sh` and check the CLI and both LaunchAgents from the intended stable installation path.
2. Build the DMG with `scripts/build-dmg.sh`. The script mounts it read-only, checks the installed files and signature, detaches it, and writes the SHA-256 sidecar.
3. For public distribution, sign using a Developer ID identity and complete notarization and stapling. Generate and publish a checksum for the exact final DMG bytes.
4. Set the public repository owner, version and final SHA-256 in the Homebrew cask. Copy it to the publishing tap's `Casks/` directory and test installation and upgrade. Keep the app and disk image out of Git. [Package verification](docs/phase5-verification.md)
