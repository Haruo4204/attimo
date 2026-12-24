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

**Still here, but not part of Attimo**

`apps/desktop`, the other files in `docs`, and the front page's `CHANGELOG.md`,
`CONTRIBUTING.md`, `SECURITY.md` and `config.example.toml` describe replayed's
own app. They stay because its code and scripts refer to them.
