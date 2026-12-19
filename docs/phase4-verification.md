# Phase 4 verification on Apple Silicon

Verified on an M4 Mac mini running macOS 27.2.1 with Chrome 159.0.8154.108. Each acceptance suite used a temporary state directory. Client configuration, skill files and LaunchAgent plists were written under temporary directories. Chrome used a dedicated temporary profile and debugging port. Its process inherited the macOS home directory because with a substituted home the browser advertised the target over CDP but never reached the loopback HTTP server. Both the browser and its test controller bypassed proxies for the fixture.

## End-to-end results

| Path | Experiment | Observed result |
| --- | --- | --- |
| MCP stdio | Started the actual binary, initialized with protocol 2025-06-18, sent the initialized notification and listed tools before starting the daemon. | All 11 input schemas passed the Draft 2020-12 metaschema check. The first doctor call started the isolated daemon. A file probe returned raw fixture text inside the untrusted envelope, its SHA-256 fingerprint and an empty evidence list. A wait returned progress and matched after two samples. Watch registration, list, status, logs, job cancellation and cancellation of an in-flight wait passed. Malformed arguments and an excessive wait deadline were rejected. |
| Short CLI wait | Wrote a file containing `complete` three seconds after starting a filesystem wait with a 100 ms interval. | The CLI returned `matched` and exit code 0 after 3.08 s. |
| Covered native window | Covered the whole test window, verified its ordering, observed `Building`, then changed the label to `Build Succeeded`. Required two confirmations and `stable(250ms)`. | The window stayed covered through delivery. OCR read the new label exactly. The Shell receiver committed its event ID and deliberately returned failure on the first attempt. The outbox retried with the same ID. Two delivery attempts produced one committed receipt. |
| Background Chrome tab | Left the second tab active. Used MCP to list tabs and register a watch for the first tab's same-origin JSON status. Closed the registering MCP client before changing the status. | The target reported `hidden`. Its durable watch matched after the fixture changed, and the Shell event ID matched the daemon event. Selector, network-response JSON, HTTP 401 and login redirect checks passed on the same isolated instance. |

The native suite also exercised `furin_windows` and `furin_locate` over MCP against the fixture. An independent Python MCP SDK client negotiated protocol 2025-11-25, listed the same tools and consumed a structured probe result. The server uses the official Rust SDK for negotiation, stdio framing, progress, cancellation and tool discovery. Both structured and text fallback results carry the untrusted-data envelope.

The new terminal label initially read `Build Succeedea`. Including `Build Succeeded` in the existing English verification vocabulary allowed the second Vision pass to confirm the word at the same bounding box. The existing four multilingual labels, anchor following, AX sampling and minimization/resume checks also passed. The hash comparison now waits for the fixture's opening animation to settle before comparing visible and covered frames.

## Installation checks

- Skill installation exported the embedded file byte-for-byte, including to a custom skills directory. All three standard destinations were tested with a temporary home. A dry run created no files. A repeat install reported no changes.
- Claude, Cursor and generic JSON targets preserved an unrelated configuration object. The Codex target preserved a TOML comment and an existing table. Repeat runs kept the files byte-identical. Tests also covered invalid JSON, a conflicting server entry and a user-edited skill.
- Extension installation exported the three MV3 files, then registered the native host under a temporary NativeMessagingHosts directory. It returned both the manifest and unpacked-extension paths.
- Two LaunchAgents installed twice, reported their labels, plist locations and loaded state, then unloaded and removed their plists. The test used `furin service install --dir` with directory-specific labels and state. The normal installation uses `sh.furin.daemon` and `sh.furin.sense`.

## Reproduction

Run in a macOS GUI session with Chrome installed and Screen Recording granted to the development helper's execution identity. The default protocol suite needs only the system Python standard library. Its optional independent metaschema check uses the Python `jsonschema` package.

```sh
cargo fmt --all -- --check
cargo check --workspace
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo build --workspace
(cd macos/FurinSense && swift build && swift test)
python3 tests/phase4_macos.py protocol
uv run --isolated --with jsonschema python tests/phase4_macos.py protocol --validate-schemas
python3 tests/phase4_macos.py wait
python3 tests/phase4_macos.py native
python3 tests/phase4_macos.py browser
python3 tests/phase4_macos.py installs
```

Workspace checking, formatting and strict Clippy passed. The Rust suite passed 32 tests, including a real stdio client/server lifecycle. Swift built successfully and passed four tests.

## Before distribution

- Install the final signed app at its stable path before registering launchd, MCP client configs or the Chrome host. These registrations reference executable paths. Verify recording and Accessibility grants and notification delivery under the packaged helper's own identity.
- Load the exported extension from its final directory and register the displayed ID. The native host transport has an integration test and CDP has live Chrome coverage. The unpacked extension's toolbar grant in a daily-use profile remains a manual acceptance step.
- The end-to-end wake receiver was a local Shell adapter. Installed agent clients and their individual resume flows still need distribution smoke tests. A package upgrade should exercise existing client configuration, locally edited skills and exported extension assets, which the installers preserve on conflict.
