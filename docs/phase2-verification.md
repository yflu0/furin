# Phase 2 verification

Tested on an Apple M4 Mac mini running macOS 27.2.1. The workspace passed `cargo check --locked`, `cargo test --locked` (23 tests) and `cargo clippy --workspace --all-targets -- -D warnings`.

| Path | Verification |
| --- | --- |
| Probe, wait, watch | The CLI sampled an external command's stdout, matched a running PID, watched a newly created file and delivered a `furin.event/v1` event to shell stdin. A second wait hit its deadline with exit 2. The integration suite also checked exit 3 for a missing executable. |
| HTTP to Webhook and Shell | A local HTTP endpoint accepted a read-only POST with a custom header, returned JSON, and matched a JSONPath condition. Both wake targets received the same event. The mock receiver verified the HMAC over the exact POST body and the idempotency header. |
| Restart and redelivery | The receiver returned 503, the daemon was killed, and the new daemon retried with the original event ID. A separate running filesystem watch resumed and fired. A second test killed the daemon after the receiver had read the POST body but before it acknowledged receipt. The replayed event was identical. |
| Deadline and transaction | A timeout generated a shell callback. A forced SQLite delivery-insert failure rolled back the observation, event and state transition. Subsequent sampling committed all three with the outbox entry. |
| Isolation and retention | The socket reported mode 0600. A per-job test sampled 208 times and retained the latest 200. Tests searched the database, WAL, encrypted job sidecar and logs for a generated credential marker. The command probe's attempted file creation failed. |
| Power | With a display-policy watch active, `pmset -g assertions` listed both `PreventUserIdleSystemSleep` and `PreventUserIdleDisplaySleep` for the daemon. Both entries disappeared after the watch finished. |
| launchd | With a temporary home and state directory, service install and status reported loaded, a process probe succeeded, and uninstall returned the service to uninstalled and unloaded. |

## Operational behavior

- The scheduler chooses the earliest sample, retry or deadline and wakes when jobs change. It runs up to 16 probes and eight deliveries concurrently. Transient failures reset confirmation and back off. `--jitter-pct` varies sample spacing, and `--power none|system|display` controls idle-sleep assertions.
- SQLite uses WAL, full synchronous commits and foreign keys. Finishing a job and creating its event and pending deliveries share a transaction. Purge retains jobs with pending deliveries. Failed deliveries retry with exponential backoff from 250 ms to 256 s.
- Full bodies and command streams are available in direct probe output. Durable observations and callbacks contain fingerprints and numeric or boolean probe metadata. The SQLite database, WAL and job logs omit request headers, raw bodies, streams and private configuration. Restartable job specifications are authenticated and encrypted with ChaCha20-Poly1305 in separate mode-0600 files. The mode-0600 key is in the same private state directory. A backup containing both the key and the files can decrypt them.
- HTTP probes follow the configured endpoint directly. Supply only read-only POST queries and trusted observation commands. The macOS command wrapper uses the system sandbox to deny filesystem writes and Apple Events. The semantics of remote HTTP endpoints still depend on the service accepting the request.
- The client and daemon verify the Unix peer UID. Each connection carries one newline-delimited JSON-RPC frame. Probe bodies and each command output stream are limited to 1 MiB. Shell and Webhook events include an `event_id`, an `untrusted` flag and a framed JSON result. Consumers should deduplicate before performing side effects.
- Agent and tmux adapters were tested with local executable doubles to verify arguments, session targeting and working directories. A live notification watch completed on its first delivery attempt through the system AppleScript notification command. Desktop banner presentation and live third-party agent sessions remain unverified.
