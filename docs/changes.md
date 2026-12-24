# What changed from replayed

[Back to Attimo](../README.md)

Attimo uses the recording engine of
[replayed](https://github.com/FisiFla/replayed) (MIT or Apache 2.0). Its history
is kept in this repository.

**New in Attimo**

- `apps/attimo`: the app, its design, settings, tests and in-game notice
- `apps/attimo-listen`: hears "clip that"
- `crates/voice`: microphone noise cancellation
- `crates/recorder/src/games.rs`: tells games from other programs
- `crates/capture/src/windows_list.rs`: finds the game's window

**Changed in the engine**

- One folder per game
- A length for each save
- Encoding on the processor when no graphics card works

**Removed**

replayed's own desktop app, its documents, workflows and release scripts. They
are in this repository's history and in
[the original project](https://github.com/FisiFla/replayed).

**Still here from replayed**

`apps/replayed-cli`, `xtask` and `config.example.toml`: the engine's command line,
build tool and test settings. Some comments in the engine still mention documents
that were removed.
