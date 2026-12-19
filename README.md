# Furin

> Silent until the wind moves. Zero tokens while waiting.

Universal async watch and wakeup daemon for AI agents on macOS (Apple Silicon).

See [docs/design.md](docs/design.md) for the V0.1 architecture and engineering specification.


Build the CLI with `cargo build --release --bin furin`. From the repository root, try a filesystem wait.

```sh
target/release/furin wait fs Cargo.toml --until 'exists()' --timeout 5s --json
```

See the [agent workflow](skills/furin/SKILL.md) for watch examples and the [Phase 2 verification report](docs/phase2-verification.md) for recovery, delivery and data retention behavior.
