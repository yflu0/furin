# Phase 7 desktop and installer verification

Apple M4 Mac mini, macOS 27.2.1, macOS SDK 27.2. The release bundle targets macOS 14. Tests used temporary watch state, client configurations and scoped LaunchAgent labels.

| Change | Acceptance result |
| --- | --- |
| Finder installer | Opened the mounted image in Finder and measured the window at 660 × 400. Decoded its .DS_Store and verified icon view, hidden toolbar, status bar and sidebar, 100-point icons, Furin.app at (170, 214) and Applications at (490, 214). The background alias resolved to the image's TIFF. Its two representations measured 660 × 400 at 72 dpi and 1320 × 800 at 144 dpi. The Applications symlink, background directory and signed app were intact. The image detached cleanly. |
| English and Simplified Chinese | Switched from English to Simplified Chinese during onboarding and back in Settings. The visible window and live status menu changed language. Relaunch retained the explicit selection. Unit tests covered Simplified Chinese system selection, English fallback and the localized menu resource. |
| Dock and menu bar | Opening the release app produced a window titled Furin and regular activation policy. Toggling the Dock preference changed the running app to accessory mode, survived relaunch, and could be reversed. The menu bar item remained present. Closing and reopening restored the window. A concurrent headless helper answered its status RPC without Dock presence. |
| LaunchAgent and child PATH | Installed both scoped LaunchAgents from a process with only /usr/bin:/bin on PATH. Both plist paths contained the user-local and Homebrew directories without duplicates. Reinstall repaired an intentionally shortened PATH in an already loaded agent and preserved an unrelated preference. A background Paseo stand-in using an env shebang successfully found a user-local runtime. A separate Rust integration test checked the PATH received by a shell wake from an on-demand daemon. Both scoped services were removed. |
| First launch | Traversed all five guide steps using Accessibility, installed a CLI symlink in the disposable home, and finished the guide. Relaunch opened the overview. Replaying and skipping the guide returned to the main window. The guide and Settings use the same installer commands and permission checks. |
| Status hierarchy | The test CLI link changed from Install to Reinstall after installation. The UI uses checkmarks for ready states, warnings for unavailable services or permissions, and neutral indicators for absent integrations. The window requests 760 × 580 points and a 680 × 500 minimum. |
| Agent names | The guide and Setup share one list of eight titles and packaged logos. Antigravity, Oh My Pi, Cursor and Other Agents use standalone names; command aliases remain covered by the CLI integration suite. |
| Overview | With a real filesystem watch, the four overview cards and history panel appeared. Accessibility read the daemon PID and version, watch target and deadline. Creating the target produced a matched event in the timeline. Match totals reflect events retained in the local database. |
| Native glass | The packaged window exposed a native toolbar. The navigation split view and overview panels ran on macOS 27. The glass modifier is availability-gated and has a material-and-stroke fallback. The older OS fallback has not been exercised on a macOS 14–15 host. |
| Orchestrated wakeups | Stand-ins verified literal argument boundaries for Orca and Paseo and the untrusted event frame. The packaged CLI selected the outer Orca session over an inner Codex ID, retained the remote environment and CLI override, and returned a clear error without a safe destination. A real stdio MCP watch with an automatic destination delivered to the submitting server's stand-in. The priority test also covered Paseo, tmux, standalone Codex and an ambiguous desktop environment. Herdr and T3 Code usage is documented using the available pane, shell, notification, webhook or synchronous wait. |

## Reproduction and artifact

```sh
cargo check --workspace
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
(cd macos/FurinSense && swift build && swift test)
scripts/render-assets.sh
scripts/build-app.sh
scripts/build-dmg.sh
codesign --verify --deep --strict dist/Furin.app
(cd dist && shasum -a 256 -c Furin-0.1.0-arm64.dmg.sha256)
```

All 42 Rust tests and 10 Swift tests passed. Workspace check, strict Clippy, Swift builds, both localization resource syntax checks, ad-hoc signature verification and read-only image verification passed. The installer build now also decodes the Finder metadata after mounting. The final image was 9,884,160 bytes. Its SHA-256 and the Homebrew cask checksum are `0406f7fccf398e531983cff3d1848742b899c47b6c75cbc4143ed339bfaff5e7`.

The released bundle was launched directly. Preference-changing UI checks used the same packaged executables in a temporary copy with an isolated bundle identifier. No privacy grants or everyday agent sessions were modified. Delivery to an actual external chat was represented by local recording executables. Developer ID signing and notarization remain release steps. Tracked files and bundled files were scanned for private paths, private identifiers, credential formats and debug artifacts; no sensitive matches were found.
