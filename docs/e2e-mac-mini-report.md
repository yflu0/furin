# Installed-image acceptance on Apple M4

All five scenarios passed on macOS 27.2.1 with the arm64 0.1.0 disk image. The final image SHA-256 is `f8877a47735381e055606b0ba598ae0bc3cd00b243ce03d6ff6468db5b7185ea`. The tests used the bundled executables copied from that image, Chrome 159.0.8154.108, and Pi 1.9.1 with its existing provider and model settings.

## 1. Finder installation and the native app

The mounted image passed its checksum, Finder metadata, applications symlink, two-resolution background and strict bundle-signature checks. Finder displayed the app on the left and Applications on the right, centered in the guide slots of its 660 × 400 window. The original footer extended behind the window edge. Moving the footer up 22 points made the entire tagline visible.

The install and launch used these paths (the checkout was the working directory).

```sh
mount=/tmp/furin-e2e-tools/Furin
app=/tmp/furin-e2e-app/Furin.app
hdiutil attach -readonly -nobrowse -noautoopen -mountpoint "$mount" dist/Furin-0.1.0-arm64.dmg
open -a Finder "$mount"
ditto "$mount/Furin.app" "$app"
hdiutil detach "$mount"
codesign --verify --deep --strict "$app"
export PATH="$app/Contents/Resources/bin:$PATH"
export FURIN_HOME=/tmp/furin-e2e-home/agents/state
furin --version
furin service install --dir /tmp/furin-e2e-home/agents
furin doctor --json
open --env "FURIN_HOME=$FURIN_HOME" "$app"
```

The CLI returned `furin 0.1.0`. The isolated launchd daemon responded with version 0.1.0 and socket mode 0600. Its independently launched sense helper reported `reachable=true`, `ocr_ready=true`, `screen_recording=false`, `accessibility=false`, and `screen_locked=false` after warm-up. macOS requires a user grant for this ad-hoc installation to capture windows under its own identity. The authorized-terminal measurement appears in scenario 3.

The GUI ran with Dock activation policy `.regular`. Switching from English onboarding to Simplified Chinese, opening the overview and scrolling through all eight integrations took 6.69 seconds including capture and clean exit. Visual inspection found a second bug. SwiftUI exposed the overview labels to accessibility while WindowServer drew empty glass panels. Moving the glass into a separate background layer restored the text, status icons and controls. Captured pixels from the final install passed the two checks below. The overview check also rejected the original empty-panel capture.

```sh
swift tests/check-window-text.swift tmp/e2e-shots/app-status.png FurinSense 运行中
swift tests/check-window-text.swift tmp/e2e-shots/dmg-window.png 'Silent until the wind moves.'
```

Window-only screenshots remain locally under `tmp/e2e-shots/`:

| File | Visible evidence |
| --- | --- |
| `dmg-window.png` | Both aligned icons, the arrow and complete footer |
| `app-onboarding.png` | English welcome, language picker and navigation |
| `app-status.png` | Chinese overview, running daemon, OCR readiness, counters and recent activity |
| `app-setup.png` | Permission warnings, actions and first integrations |
| `app-agents-first.png`, `app-agents-middle.png`, `app-agents-last.png` | Scroll positions covering the names and logos for Claude Code, Codex, Antigravity, Pi, Oh My Pi, OpenCode, Cursor and Other Agents |

## 2. File watch and same-session Pi resume

The isolated Skill was loaded by the real Pi print-mode process. Its first turn ran the following watch itself. Pi exited successfully in 18.7 seconds, and `furin list --json` showed the watch running with the file absent.

```sh
p=/tmp/furin-e2e-pi
furin skill install --target pi --dir "$p/skills"
# First turn: ask Pi to register the following watch, return its ID and exit.
pi --session "$p/session.jsonl" --skill "$p/skills/furin/SKILL.md" -p "$registration_prompt"
furin watch fs "$p/build-done.json" --until 'exists()' --every 2s --timeout 5m \
  --wake "pi:$p/session.jsonl" --cwd "$p" \
  --context 'Read build-done.json in the current project, then write version and duration_sec into report.md.' --json
# Test driver, after the first Pi process exited and the watch was running:
sleep 6
printf '%s' '{"status":"SUCCESS","version":"0.1.0","duration_sec":18}' > "$p/build-done.json"
furin logs "$job_id" --json
```

The installed daemon launched Pi using `--session <file> -p <prompt>`. Its log contained a matched event and one successful delivery. The report and delivery receipt appeared within 20.4 seconds of writing the file. The same JSONL contained exactly two user turns, the first turn's watch tool call, the framed wake event, and the resumed agent's read and write calls. The report contained:

```text
# Build report

- version: 0.1.0
- duration_sec: 18
```

## 3. Fully covered native window

For this case the already-authorized terminal launched the installed helper and daemon on separate test sockets. Screen Recording and Accessibility both reported true in that launch context. The AppKit fixture used the repository window fixture with the two build-state labels set to the acceptance strings. An opaque, borderless window covered the target's entire frame. WindowServer ordering was checked before the text transition and again after the match.

```sh
p=/tmp/furin-e2e-visual
export FURIN_HOME="$p/state"
"$app/Contents/MacOS/FurinSense" serve &
"$app/Contents/Resources/bin/furind" daemon &
furin probe visual --window "$window_id"
furin watch visual --window "$window_id" \
  --until 'text contains "BUILD SUCCEEDED" && stable(2s)' --confirm 2 --every 1s \
  --timeout 3m --wake "pi:$p/session.jsonl" --cwd "$p" \
  --context 'Write OK into visual-ok.txt in this directory on receiving a matched Furin visual event.'
```

OCR read `Building package...` while covered. Four samples over five seconds produced zero events. After the covered label changed to `BUILD SUCCEEDED`, the watch matched in 4.24 seconds. Pi resumed the prepared real session and wrote `OK` to a fresh `visual-ok.txt`. Delivery succeeded on the first attempt. Elapsed time was 22.47 seconds with the session already prepared.

## 4. Hidden Chrome tab and the observed artifact

Real Chrome ran with a temporary profile, a loopback debugging port and `--no-proxy-server`. A second foreground tab kept the target hidden. The test first verified `document.visibilityState == "hidden"` and read `{"state":"BUILDING"}` from the target page's same-origin endpoint.

```sh
p=/tmp/furin-e2e-browser
furin probe browser --cdp "$debug" --target-id "$tab" --eval 'document.visibilityState'
furin watch browser --cdp "$debug" --target-id "$tab" --fetch /api/status \
  --until 'json($.state) == "READY"' --every 1s --timeout 3m \
  --wake "pi:$p/session.jsonl" --cwd "$p" --context "$extract_artifact_instruction"
```

The first image matched and delivered an event but omitted the artifact filename. Pi correctly declined to guess or refetch it. The fix passes a bounded artifact basename from matched browser fetches to wake recipients. Pending delivery data is authenticated and encrypted, survives restart, and is removed once all targets acknowledge. Logs retain the original redacted summary. A storage regression test covers restart, multiple targets, field filtering and cleanup.

With the final image, the test server switched to `{"state":"READY","artifact":"furin-0.1.0.dmg"}` after eight seconds with zero earlier matches. The hidden tab matched 0.17 seconds after transition. The framed Pi turn contained the observed artifact, and Pi's file tool wrote `furin-0.1.0.dmg` to a fresh `browser-ok.txt`. Total elapsed time was 34.23 seconds with one delivery attempt.

## 5. MCP and automatic wake routing

A JSON-RPC client opened the installed `furin mcp` over stdio, negotiated protocol `2025-06-18`, sent `notifications/initialized`, listed 11 tools and called `furin_doctor`. The client called `furin_wait` with an absent file, condition `exists()`, interval 200 ms and timeout 8 s. A two-second timer created the file. The live wait returned `matched` after 2.16 seconds, and closing stdin exited the server successfully.

Both CLI routing cases registered `furin watch fs "$trigger" --until 'exists()' --every 1s --timeout 1m --wake auto` before touching the file.

| Registration environment | Actual recipient and result |
| --- | --- |
| Current test chat's `ORCA_AGENT_SESSION_ID` and real Orca CLI | Real `orca agent send` accepted the event for the registering chat. The daemon recorded one successful dispatch in 1.51 s. This measures dispatch acceptance. |
| Dedicated real tmux pane's `TMUX_PANE`, outer agent variables cleared | The daemon recorded one successful dispatch in 1.15 s. `tmux capture-pane` contained the matching job and event IDs. |

## Release checks and cleanup

`cargo test --workspace` passed 43 tests. Workspace check, strict all-target Clippy, Swift build and Swift tests passed. Assets were rendered locally. The rebuilt app passed strict deep signing verification. The DMG build verified the Finder coordinates, both TIFF scales, mounted bundle signature, Applications link and SHA-256 sidecar. The repository and installed-bundle privacy checks found zero matches under the release scan patterns.

Test-only services, windows, Chrome profile, Pi sessions, fixtures, tmux session and temporary installation were removed after evidence collection. Agent integrations and Pi provider settings were left as configured. The two onboarding preferences were restored, and the screenshots, final image, app and checksum remain in the local workspace.

Homebrew temporarily installed tmux and its missing dependencies. The added formulae were removed. Homebrew also updated the previously installed CA certificate bundle from 2026-08-13 to 2026-12-03 during dependency resolution.
