# Furin — Universal Async Watch & Wakeup Daemon for AI Agents on macOS

> *Silent until the wind moves. Zero tokens while waiting.*
>
> **V0.1 Target**: Apple Silicon macOS (`aarch64-apple-darwin`, macOS 14+) + Chrome/Chromium (MV3 Native Messaging extension + CDP direct). Architecture reserves clean `Probe` and `BrowserDriver` traits for Safari, Firefox (WebDriver BiDi), and Linux core in V0.2+.

---

## 1. Product Positioning

- **Pitch (EN)**: *Let your agent go to sleep. Furin watches any API, CLI, logged-in Chrome page, or native Mac window locally with zero tokens, and wakes the exact agent session the moment something changes.*
- **Pitch (ZH)**: 让 Agent 放心休眠。Furin 在本机静默监控 API、CLI、已登录 Chrome 网页或任意 Mac 窗口，等待期间 0 Token 消耗，状态一变精准唤醒原 Agent 会话继续闭环。
- **Core differentiators**:
  1. **Both sync `wait` and long-running async `watch`**: Short waits (<10m) return inline via CLI/MCP; long waits (hours) persist in SQLite inside `furind` so the agent frees its session immediately and wakes on match, error, or deadline.
  2. **Tiered Probes (deterministic first, visual fallback last)**:
     - **Tier 1 (Zero false positives)**: `http` (REST/JSONPath), `cmd` (CLI exit code / stdout), `fs` (file/dir), `proc` (PID/process).
     - **Tier 2 (Logged-in Chrome, V0.1)**: `browser` via pluggable `BrowserDriver` — ultra-thin MV3 Native Messaging extension (reuses user's everyday default Chrome profile, bypassing Chrome 136 `--remote-debugging-port` default-profile block) + CDP direct (for `chrome://inspect/#remote-debugging` or dedicated debug profiles). Supports page-context read-only `fetch`, network response capture, and DOM selector queries — immune to tab switching, window occlusion, and screen lock.
     - **Tier 3 (macOS native fallback)**: `ax` (`AXUIElement` accessibility tree) + `visual` (`ScreenCaptureKit` `desktopIndependentWindow` crop + dHash diff + Apple Vision `VNRecognizeTextRequest` local OCR + anchor-relative normalized coordinates + `confirm` & `stable` anti-false-positive discipline).
  3. **Zero manual box-drawing**: Agents autonomously discover windows (`furin windows`) and anchor regions (`furin locate`) via OCR/AX.
  4. **Agent-agnostic wakeups**: MCP return, Claude Code (`claude --resume`), Codex (`codex exec resume`), OpenCode, Pi, `tmux` pane injection, HTTP Webhook (HMAC-SHA256), Shell command template, macOS native notification.

---

## 2. System Architecture & Tech Stack

```text
   AI Agents / Users                     Furin (Local macOS User Session)
 ┌───────────────────┐   stdio MCP   ┌───────────────────────────────────────────────────┐
 │ Claude Code       │──────────────▶│ furin mcp ─┐                                      │
 │ Codex / OpenCode  │   CLI         │ furin cli ─┼─ UDS JSON-RPC ─▶ furind (Rust)       │
 │ Pi / Cursor / Any │──────────────▶│            ┘  ~/.furin/furin.sock (0600)          │
 └────────▲──────────┘               │  ┌──────────────────────────────────────────────┐ │
          │                          │  │ Scheduler  (tokio, jitter, backoff, deadline)│ │
          │                          │  │ Evaluator  (Condition DSL, confirm, cooldown)│ │
          │                          │  │ Store      (SQLite WAL: jobs/obs/events/outb)│ │
          │                          │  │ Power      (IOPMAssertion, sleep/wake/lock)  │ │
          │                          │  └───────┬────────────────┬────────────────┬────┘ │
          │                          │  Tier 1  │ Tier 2         │ Tier 3/4       │      │
          │                          │  http/cmd│ BrowserDriver  │ UDS JSON-RPC   │      │
          │                          │  fs/proc │ - MV3 Ext (NM) │                ▼      │
          │                          │          │ - CDP Direct   │ ┌────────────────────┐│
          │                          │          │ (V0.2: Safari/ │ │ FurinSense (Swift) ││
          │                          │          │  Firefox BiDi) │ │ Inside Furin.app   ││
          │                          │                           │ │ Stable TCC identity││
          │                          │                           │ │ ScreenCaptureKit   ││
          │                          │                           │ │ Vision / AX / Noti ││
          │                          │                           │ └────────────────────┘│
          │                          │  Wakers (Transactional Outbox + event_id dedupe)  │
          └──────────────────────────┤  mcp | claude | codex | opencode | pi | tmux |    │
               Wake / Return         │  webhook | shell | notify                         │
                                     └───────────────────────────────────────────────────┘
          Process Supervision: launchd LaunchAgent (sh.furin.daemon & sh.furin.sense)
```

### Stack Decision: Rust Core Daemon + Thin Swift Native Helper + Chrome MV3 Extension
- **Rust core (`furin` binary with `daemon` & `mcp` subcommands)**: `tokio`, `rusqlite` (WAL), `reqwest`, `serde_json_path`, `chromiumoxide` (or lightweight `tokio-tungstenite` CDP client), `rmcp` (or clean JSON-RPC 2.0 stdio MCP), `clap`.
- **Swift helper (`FurinSense`, packaged inside `Furin.app`)**: Compiled via Swift Package Manager (`swift build`) + `codesign` into `Furin.app` (fixed bundle ID `sh.furin.app`). Launched independently by `launchd` (never `fork/exec` from `furind`) so macOS TCC attributes Screen Recording / Accessibility permissions stably to `Furin.app`, surviving Rust binary rebuilds.
- **Chrome MV3 Extension (`extension/chrome/`)**: ~200 lines of auditable, read-only JS connecting to a tiny Native Messaging host shim (`furin bridge-nm`) via standard Chrome Native Messaging (`~/Library/Application Support/Google/Chrome/NativeMessagingHosts/sh.furin.bridge.json`).
- **Distribution (V0.1)**: Single `Furin.app` bundle containing `FurinSense` + `furin` CLI (with embedded `SKILL.md`), packaged as `Furin-v0.1.0-arm64.dmg` + Homebrew Cask (`brew install --cask <tap>/furin`) + Chrome extension directory/zip.

---

## 3. Core Abstractions & Data Model

### 3.1 `Probe` & `BrowserDriver` Traits
- `ProbeKind`: `http | cmd | fs | proc | browser | ax | visual`
- `Observation`: `{ value: Value, text: Option<String>, fingerprint: String, evidence: Vec<Evidence>, at: DateTime<Utc> }`
- `ProbeError`: `Transient(String)` | `TargetLost(String)` | `AuthExpired(String)` | `Blocked(BlockReason)` (`Locked`, `Minimized`, `Offscreen`, `PermissionDenied`)
- `BrowserDriver` trait (pluggable):
  - V0.1: `ChromeExtensionDriver` (Native Messaging), `CdpDriver` (direct WebSocket CDP)
  - V0.2+: `SafariAppleScriptDriver`, `FirefoxBiDiDriver`

### 3.2 Condition DSL
```text
expr := term (("&&" | "||") term)* | "!" term | "(" expr ")"
term := "changed"
      | "stable(" dur ")"
      | "exit" cmp int
      | "status" cmp int
      | "json(" jsonpath ")" op value
      | "text" ("~" regex | "contains" str)
      | "exists(" selector ")" | "gone(" selector ")"
op   := "==" | "!=" | ">" | ">=" | "<" | "<=" | "in" | "~"
```
- Hit discipline: `confirm` (default `2` for visual, `1` or `2` configurable for Tier 1/2), `cooldown` (for `repeat` mode), `baseline`.

### 3.3 SQLite WAL Schema (`~/.furin/state.db`)
- `jobs`: `id` (ULID `w_...`), `name`, `mode` (`once|repeat`), `state` (`pending|running|suspended|matched|timed_out|failed|cancelled`), `probe_kind`, `probe_spec`, `condition`, `condition_ast`, `interval_ms`, `jitter_pct`, `confirm_n`, `cooldown_ms`, `deadline_at`, `wake_spec`, `context`, `origin`, `power_policy` (`none|system|display`), `consecutive`, `last_fp`, `last_sample_at`, `next_run_at`, `created_at`, `updated_at`.
- `observations`: rolling ring buffer (max 200 per job or 7 days).
- `events`: `id` (`e_...`), `job_id`, `kind` (`matched|timed_out|error|cancelled`), `payload`, `created_at`.
- `deliveries`: transactional outbox (`event_id`, `target`, `state`, `attempts`, `next_try_at`, `last_error`, `UNIQUE(event_id, target)`).

### 3.4 Event Payload (`furin.event/v1`)
Includes `schema`, `event_id`, `kind`, `job`, `probe`, `condition`, `result` (`value`, `text`, `diff`), `evidence` (local file paths only), `timing` (`created_at`, `matched_at`, `samples`, `suspended_ms`), `context`, and `untrusted: true`. Wake prompts wrap external data in `<<<FURIN_DATA ... FURIN_DATA>>>` markers to mitigate prompt injection.

---

## 4. CLI, MCP & `SKILL.md`

### CLI Commands
- Discovery: `furin windows`, `furin locate --window <id> --text <anchor>`
- Validation: `furin probe <kind> ... --until <expr> --once`
- Sync wait: `furin wait <kind> ... --until <expr> --every <dur> --timeout <dur>` (exit `0` matched, `2` timed_out, `3` error)
- Async watch: `furin watch <kind> ... --until <expr> --every <dur> --timeout <dur> --wake <target> [--context <note>]`
- Management: `furin list`, `furin get <id>`, `furin cancel <id|--all>`, `furin logs <id>`, `furin purge`
- Setup & Integrations: `furin doctor`, `furin mcp`, `furin service install|uninstall|status`, `furin skill install`, `furin mcp install`, `furin extension install`

### MCP Tools (`furin mcp` via stdio)
`furin_windows`, `furin_locate`, `furin_tabs`, `furin_probe`, `furin_wait` (max 10m with MCP progress notifications), `furin_watch` (up to 24h), `furin_list`, `furin_status`, `furin_cancel`, `furin_logs`, `furin_doctor`.

---

## 5. macOS Implementation Guardrails & Spike Verification (Phase 1)

Before writing full implementation, Phase 1 must verify on real Apple Silicon macOS:
1. `ScreenCaptureKit` (`SCContentFilter(desktopIndependentWindow:)` + `SCScreenshotManager.captureImage`) under: visible, occluded, minimized, other Space, screen locked.
2. Apple Vision `VNRecognizeTextRequest` (`zh-Hans`, `en-US`, `usesLanguageCorrection = false`) latency, accuracy, coordinate conversion (bottom-left -> top-left normalized), dHash + `stable` false-positive rate.
3. Chrome MV3 Native Messaging handshake & background tab read-only `fetch`/DOM query + Chrome 136+ CDP (`chrome://inspect/#remote-debugging` or dedicated `--user-data-dir`) behavior.
4. `IOPMAssertion` (`PreventUserIdleSystemSleep` / optional `PreventUserIdleDisplaySleep`) + `CGSessionCopyCurrentDictionary` screen-lock detection + `NSWorkspace` sleep/wake hooks.

---

## 6. Repository Layout

```text
furin/
├── Cargo.toml
├── AGENTS.md
├── docs/
│   └── design.md
├── proto/
│   └── sense-rpc.schema.json
├── crates/
│   ├── furin-core/          # models, Condition DSL, scheduler, SQLite store/outbox, power
│   ├── furin-probes/        # http, cmd, fs, proc, browser (NM + CDP), ax/visual client adapter
│   ├── furin-sense-client/  # UDS JSON-RPC client to FurinSense
│   ├── furin-wake/          # wakers + outbox delivery + prompt framing
│   ├── furin-mcp/           # stdio MCP server
│   └── furin-cli/           # furin binary (CLI + daemon + bridge-nm + embedded SKILL.md)
├── macos/
│   └── FurinSense/          # Swift Package (ScreenCaptureKit, Vision, AX, Notify, UDS RPC)
├── extension/
│   └── chrome/              # Read-only MV3 Native Messaging extension
├── skills/
│   └── furin/SKILL.md
├── packaging/               # Furin.app assembler, codesign, DMG & Homebrew Cask templates
└── examples/
```
