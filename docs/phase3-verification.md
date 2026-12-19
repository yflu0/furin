# Phase 3 verification on Apple Silicon

Tested on an M4 Mac mini with macOS 27.2.1, Apple Swift 6.4.2 and Google Chrome 159.0.8154.108. The window titles, text, responses and hashes below come from local test fixtures.

## Vision accuracy and latency

Phase 1 measured 12,983.8 ms on the first Vision request and 13,195.8 ms after a rebuild. Its 800 × 360 fixture returned `Build Failea`. Phase 3 added a fourth status word and varied scale, language order, language correction and the custom vocabulary on the same four-line layout. Each table row covers all four combinations of the last two settings.

| Scale and first language | Result on the generated PNG |
| --- | --- |
| 1×, Chinese first | Both Chinese labels correct. All four runs returned `Build Failea` and `SuCcesS`. |
| 1×, English first | Both English labels correct. Chinese lines were missing or unreadable. |
| 2×, Chinese first | All four runs returned `构建中`, `打包成功`, `Build Failed` and `Success` exactly. Warm requests took 83.4–107.7 ms. |
| 2×, English first | Both English labels correct. Neither Chinese label appeared. |

The helper requests at least two pixels per window point and converts captured pixels to sRGB for Vision. It starts with Chinese-first recognition. For an unresolved Latin line, a second English pass can supply an exact status word if its box overlaps the original at the same position. In the live window, an incidental title word still read `fikture`. The four status labels were correct in all four full-window samples.

The resident helper prewarms both language configurations. Three service starts reached readiness after 25.76, 27.22 and 26.24 s. During initialization, `status` responds and visual watches suspend. The final run used a 1240 × 744 capture. End-to-end time includes ScreenCaptureKit capture, OCR, dHash, JSON and the socket round trip.

| Window state | Vision ms | End-to-end ms | dHash |
| --- | ---: | ---: | --- |
| Visible | 227.8 | 341.6 | `71908080c0808001` |
| Fully covered, first read | 186.6 | 253.7 | `71908080c0808001` |
| Fully covered, second read | 200.7 | 265.6 | `71908080c0808001` |
| Fully covered, third read | 164.6 | 216.5 | `71908080c0808001` |

## Window watches and deployment

A fixture placed a second opaque window above the entire target and confirmed its position in the window order. Through the mode-0600 socket, a visual watch matched `text contains "Build Failed" && stable(250ms)` with two confirmations and delivered its Shell callback. After the labels moved 40 points, the normalized left edge of the Success anchor moved from 0.050835 to 0.115361. The same anchor-relative crop read Success before and after movement and excluded the adjacent Build Failed line. Minimizing the fixture suspended the watch. Restoring it allowed a match. A separate AX observation read Success from the same window.

The daemon integration test used a simulated helper to substitute a replacement window ID, revoke and restore screen access between confirmations, introduce a one-bit hash variation and remove an anchor. It checked fresh confirmations after resumption, failure after three anchor misses and timeout while suspended. Screen lock uses the session lock flag. The physical desktop was left unlocked. Different Spaces and a visible notification banner remain unverified.

Both independent LaunchAgents loaded and unloaded in the GUI login session using temporary state and plist paths. The development invocation had both Screen Recording and Accessibility. The separately launched ad-hoc signed app reported both permissions false. To monitor windows under that identity, place the app at its final path, grant it **Screen & System Audio Recording** and **Accessibility** on the Mac desktop, restart the helper if macOS requests it, and recheck `furin doctor --json`. Re-signing an ad-hoc build can require a fresh grant. Notification delivery also requires a bundled helper and notification authorization.

## Chrome and Native Messaging

Chrome ran in a separate temporary profile on a loopback debugging port. The fixture opened two tabs and activated the second. The observation target reported `document.visibilityState == "hidden"`. Tests selected it by target ID and URL pattern, queried a DOM selector over a page WebSocket, used automatic endpoint discovery for a same-origin JSON GET, and read the bounded JSON body of a matching network response. Three consecutive runs passed with fresh profiles. The status endpoint changed from false to true while the tab stayed in the background. A durable browser watch matched and delivered its Shell event. HTTP 401 and a redirect to the login page each terminated a watch with `auth_expired`. The harness terminated its browser and removed its profile.

The MV3 transport tests covered Unicode and consecutive native-endian four-byte frames, invalid lengths, truncated frames, invalid JSON, same-user socket relay and request ID correlation. The integration test installed a host manifest in a temporary home, launched the generated shim, supplied a simulated Chrome extension over stdin/stdout and obtained a matched selector through the daemon and CLI. Chrome's toolbar grant and the unpacked extension lifecycle in a daily-use profile still require a manual check. The extension only exposes tabs for which the user selected the toolbar action.

## Reproduction

Run from the worktree root in a macOS GUI session. The native smoke needs screen recording access for its development invocation. It exercises AX when that identity has Accessibility access.

```sh
cargo fmt --all -- --check
cargo test
cargo clippy --workspace --all-targets -- -D warnings
cargo build
(cd macos/FurinSense && swift build && swift test && swift run FurinSense ocr-test --matrix)
python3 tests/phase3_macos.py native
python3 tests/phase3_macos.py browser
```

The Rust suite passed 28 tests. Swift passed four tests covering normalized coordinates, request validation and multilingual OCR. The Command Line Tools linker emitted warnings for two absent search directories. Both live suites use temporary state, and their Shell callbacks write only to the fixture directory.
