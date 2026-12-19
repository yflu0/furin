# Phase 1 spike on Apple Silicon

Measured on 2026-12-19 on an Apple M4 Mac mini running macOS 27.2.1 (26B131). The helper targets macOS 14 and later. Runtime measurements cover this machine and OS version.

## Build and protocol

| Check | Observed result |
| --- | --- |
| `cargo check && cargo test` | All six crates compiled with Rust 1.100.1. The Rust skeleton has no unit tests yet. |
| `cargo run -q --bin furin -- --version` and `--help` | Printed `furin 0.1.0` and usage with both flags. |
| `swift build` and `swift test` in `macos/FurinSense` | Apple Swift 6.4.2 built the executable and passed one coordinate-conversion test. The Command Line Tools linker warned about two missing search directories. |
| JSON-RPC schema | Draft 2020-12 validation passed for the schema, all seven request shapes, a success and a parse error. A capture request missing its window ID was rejected. |
| Chrome extension | The manifest parsed and the background service worker passed a JavaScript syntax check. |

The schema specifies the wire contract. A running UDS service, peer UID checks, launchd integration and wake delivery are later implementation work.

## Window discovery and capture

`windows` returned **14** on-screen layer-zero windows, excluding desktop elements. Output contains window IDs and bounds. The count is a snapshot.

Screen Recording preflight returned **granted** for the development invocation. No manual TCC change was needed on this Mac mini. The helper briefly displayed a solid red 160 × 100-point AppKit window, captured it with `SCContentFilter(desktopIndependentWindow:)` and `SCScreenshotManager.captureImage`, then covered it with an equally sized opaque blue window and repeated the capture. It checked the WindowServer stacking order and sampled a 4 × 4-pixel area of the composited desktop at the fixture center. No desktop screenshots were written to disk.

| Center sample (sRGB, rounded) | Visible | Fully covered |
| --- | --- | --- |
| Composited desktop | (1.000, 0.350, 0.151) | (0.151, 0.442, 1.000) |
| Window-specific capture | (0.985, 0.291, 0.069) | (0.985, 0.291, 0.069) |

The desktop sample changed from red to blue while the captured target stayed red.

## Vision OCR

Each invocation generated and decoded an 800 × 360 PNG (18,091 bytes) and issued one accurate Vision request with `zh-Hans` and `en-US` and language correction disabled. Times below cover the synchronous Vision request only. Each run started a new helper process.

| Run | Vision time |
| --- | ---: |
| First observed | 12,983.8 ms |
| Second | 198.4 ms |
| Third | 138.6 ms |
| After rebuilding the helper | 13,195.8 ms |

| Generated line | Top candidate on all four runs | x | y | width | height |
| --- | --- | ---: | ---: | ---: | ---: |
| 构建中 | 构建中 | 0.0475 | 0.1333 | 0.1850 | 0.1389 |
| 打包成功 | 打包成功 | 0.0471 | 0.4187 | 0.2483 | 0.1459 |
| Build Failed | Build Failea | 0.0500 | 0.7278 | 0.3125 | 0.1111 |

The normalized bounding box uses `(minX, 1 − maxY, width, height)` for a top-left origin. Two of three lines matched exactly on every run. The repeatable final-letter substitution would cause a missed exact-text condition even with two consecutive confirmations. The source of the first-run latency difference was not isolated.

## Power and session state

`power-test` created a named `PreventUserIdleSystemSleep` assertion and held it for three seconds. While it was held, `pmset -g assertions` listed `PreventUserIdleSystemSleep named: "FurinSense power-test"`. IOKit returned success on release and the named entry disappeared from the next sample. No display-sleep assertion was requested.

`CGSessionCopyCurrentDictionary` returned a session dictionary without the `CGSSessionScreenIsLocked` key. The helper reported `lock_key_present: false` and inferred `screen_locked: false`. This run did not exercise a locked session.

## Chrome inventory

The bundle at `/Applications/Google Chrome.app` reported version **159.0.8154.108** in `Contents/Info.plist`. The user-level `~/Library/Application Support/Google/Chrome/NativeMessagingHosts/` directory existed and contained no `sh.furin.bridge.json`. The system-level `/Library/Google/Chrome/NativeMessagingHosts/` directory also existed and had no Furin host manifest. Chrome was not launched or reconfigured.

## Reproduce

From the repository root, run the Rust checks above. From `macos/FurinSense`, run the following in a graphical login session. Swift tests use the Swift Testing framework.

```sh
swift build
swift test
helper="$(swift build --show-bin-path)/FurinSense"
"$helper" windows
"$helper" ocr-test
"$helper" capture-test
"$helper" power-test &
power_pid=$!
sleep 1
pmset -g assertions | grep -F 'FurinSense power-test'
wait "$power_pid"
pmset -g assertions | grep -F 'FurinSense power-test'
```

The final shell filter should find no matching assertion. On this Command Line Tools installation, plain `swift test` passed once with the final sources but failed after a clean rebuild because the compiler could not locate the installed Swift Testing macro plugin. This command passed against the same clean build by specifying the plugin shipped with the selected compiler.

```sh
swift_bin_dir="$(dirname "$(xcrun --find swiftc)")"
swift test -Xswiftc -load-plugin-library \
  -Xswiftc "$swift_bin_dir/../lib/swift/host/plugins/testing/libTestingMacros.dylib"
```

If capture returns `screen_recording_permission_denied`, open System Settings → Privacy & Security → Screen & System Audio Recording on the Mac desktop, enable the app macOS attributes the invocation to, relaunch it and repeat `capture-test`.

## Phase 2 verification gaps

- Repeat capture against a separate application's test window and a signed, independently launched helper. The current TCC grant applies to this development invocation. Minimized windows, other Spaces and screen lock remain unmeasured.
- Test OCR with representative fonts and scaling, measure first-observation latency and evaluate dHash and stability thresholds on changing windows.
- Verify locked-state transitions and sleep/wake notifications in a controlled session. The power assertion measurement covers idle system sleep prevention.
- The Chrome check was read-only. Native Messaging handshake, background DOM reads and CDP behavior still require the bridge and a test profile.
