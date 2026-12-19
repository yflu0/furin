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

For desktop changes, use the test-owned windows, loopback HTTP fixture and temporary Chrome profile. Record OS and tool versions with measurements. Keep desktop captures, private URLs, account names, credentials and real agent session IDs out of issues and commits. [Desktop checks](tests/phase4_macos.py)

The editable artwork lives in `mac/` and `docs/assets/src/`, with the architecture drawing in `docs/assets/architecture.svg`. Run `scripts/render-assets.sh` after a source change and include the corresponding rendered assets. Use an installed Google Chrome or set `CHROME_BIN` to its executable. No network assets or npm packages are required.

Keep commits focused and use English Conventional Commit subjects. Describe the user-visible change, how to reproduce it and the checks run in the pull request.

## Preparing a release

1. Set matching versions in the workspace manifest, app Info.plist and Chrome extension manifest. To rehearse a candidate, manually run the Release workflow from its branch with the planned tag and dry-run enabled.
2. Push the matching version tag to build and publish. The workflow tests the tagged commit, builds the Apple Silicon app, mounts and verifies the image, and checks its SHA-256. To publish manually, select the release tag as the workflow ref.
3. For Developer ID signing, configure the Actions secrets `DEVELOPER_ID_P12` (base64-encoded certificate and private key) and `DEVELOPER_ID_PASSWORD` (export password). For notarization also supply App Store Connect team API credentials in `NOTARY_KEY_P8` (PEM), `NOTARY_KEY_ID` and `NOTARY_ISSUER_ID`. Without signing credentials the workflow builds an ad-hoc signed image.
4. Verify the published DMG against its SHA-256 sidecar before installing. Keep both artifacts out of Git.
