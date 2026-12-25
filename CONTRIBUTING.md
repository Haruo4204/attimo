# Contributing

Bug reports and pull requests are welcome.

## Reporting a bug

Include your Windows version, graphics card and the game. The results of
**Settings > Tests** help a lot, and so do the last lines of
`%LOCALAPPDATA%\attimo\attimo.log`. The log can contain file paths and game names,
so read it before you post it.

## Rules every change keeps

- Record the game window or nothing. No desktop fallback.
- No injection, hooks, access to another process's memory, or simulated input.
  `scripts/check-forbidden-apis.sh` must pass.
- No network access outside `apps/attimo/src/update.rs`, and nothing about the user in it.
- Nothing may block the recording thread. If an enhancement fails, record the
  original instead.
- Say what you tested and on what hardware. If you couldn't test something, say that.

## Before opening a pull request

```sh
bash scripts/check-forbidden-apis.sh
cargo test -p replayed-events -p replayed-store -p replayed-media
cd apps/attimo && cargo test --release --features tauri/custom-protocol
```

See [docs/development.md](docs/development.md) for setup.
